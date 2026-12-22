    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    #[test]
    fn repaired_note_has_a_distinct_name_link_and_no_false_mention() {
        let temp = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Test", temp.path());
        let before = splat::content::formats::patch_model(
            &crate::library::note_text("Rook", "world", None),
            &[(
                "splat_world",
                Some(serde_yaml_ng::from_str("{type: npc}").unwrap()),
            )],
        )
        .unwrap();
        let original = Entry::parse("Rook.md", &before).unwrap();
        let id = Uuid::new_v4();
        let after =
            crate::content_workspace::new_note_identity(&before, "Rook copy.md", id).unwrap();
        std::fs::write(temp.path().join("Rook.md"), before).unwrap();
        std::fs::write(temp.path().join("Rook copy.md"), after).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert_eq!(index.items[index.by_id[&id]].entry.name, "Rook copy");
        assert!(index.mentions_of(id).is_empty());
        assert!(
            matches!(index.resolve_link("Rook", None), Go::Item(at, _) if index.items[at].entry.id == original.id)
        );
    }

    #[test]
    fn package_files_are_checked_without_an_active_campaign() {
        use std::fs;
        let folder = tempfile::tempdir().unwrap();
        let modules = vec![Module {
            id: Uuid::new_v4(),
            name: "Watch".into(),
            path: folder.path().to_owned(),
        }];
        let path = folder.path().join("Wolf.md");
        fs::write(&path, "# Wolf\n").unwrap();
        let before = walk_stamps(&modules, None);
        fs::write(&path, "# Wolf\n\nA changed creature.\n").unwrap();
        let edited = walk_stamps(&modules, None);
        assert_ne!(before, edited);
        // A file that moved between a load's first and last stamp keeps no stamp: the next
        // check follows it although it holds the same bytes as at the load's end. One that did
        // not move is not followed.
        let seen = FilesSeen::around(before.clone(), &edited);
        assert_eq!(seen.changed(&edited), vec![path.clone()]);
        assert_eq!(
            FilesSeen::around(edited.clone(), &edited).changed(&edited),
            Vec::<std::path::PathBuf>::new()
        );
        fs::remove_file(path).unwrap();
        assert_ne!(edited, walk_stamps(&modules, None));
    }

    #[test]
    fn a_package_named_campaign_is_not_the_dms_own_entry() {
        let mut item = ContentIndex::load(&[], None).unwrap().items.remove(0);
        let item = Arc::get_mut(&mut item).expect("the only copy");
        item.owner = "Campaign Companion".into();
        item.private = false;
        item.from_sheet = false;
        assert_eq!(item.origin(), Origin::Book, "a package ranks with the book");
        item.owner = "Campaign · Emberfall".into();
        item.private = true;
        assert_eq!(item.origin(), Origin::Own, "the DM's own entry ranks first");
        item.from_sheet = true;
        assert_eq!(item.origin(), Origin::Sheet, "a sheet's copy ranks last");
    }

    fn browsed_lookup() -> Lookup {
        let mut lookup = Lookup {
            open: true,
            index: Some(Arc::new(ContentIndex::load(&[], None).unwrap())),
            ..Default::default()
        };
        lookup.navigate(0);
        lookup.navigate(1);
        lookup
    }

    #[test]
    fn forward_returns_to_what_back_left_until_another_entry() {
        let mut lookup = browsed_lookup();
        lookup.step(Step::Back);
        assert_eq!(lookup.current, Some(0));
        lookup.step(Step::Forward);
        assert_eq!(lookup.current, Some(1));
        lookup.step(Step::Back);
        lookup.navigate(2);
        assert!(
            lookup.trail.peek(Step::Forward).is_none(),
            "a new entry starts a new trail"
        );
        lookup.reading_written = Some(0);
        lookup.step(Step::Forward);
        assert_eq!(
            lookup.reading_written,
            Some(0),
            "nothing ahead keeps the note open"
        );

        // Round 29 (FL4, the lead's packet): Back's trail holds what was ON SCREEN: an entry, a
        // found note or the held NPC's card, each by a lasting identity. Open A, then B, then a
        // found note: Back returns to B, and Forward to the note.
        let notes = || {
            vec![
                Written {
                    title: "Tonight".into(),
                    detail: "Session".into(),
                    text: "The missing captain".into(),
                    place: WrittenIn::Session(Uuid::from_u128(1)),
                },
                Written {
                    title: "Ferry".into(),
                    detail: "Event".into(),
                    text: "The ferry burns".into(),
                    place: WrittenIn::Event("ferry".into()),
                },
            ]
        };
        // A found note is named by where it lives, never by its place among the results: the
        // notes are read again in another order below.
        let tonight = WrittenIn::Session(Uuid::from_u128(1));
        let note_on_screen = |lookup: &Lookup| match lookup.showing() {
            Showing::Written(at) => Some(lookup.written[at].place.clone()),
            _ => None,
        };
        lookup.set_written(notes());
        lookup.navigate(3);
        lookup.navigate(4);
        lookup.show_now(Landing::Written(0));
        lookup.step(Step::Back);
        assert_eq!(
            (lookup.showing(), lookup.current),
            (Showing::Entry(4), Some(4)),
            "Back from the found note returns to B, the entry on screen before it"
        );
        lookup.step(Step::Forward);
        assert_eq!(
            note_on_screen(&lookup),
            Some(tonight.clone()),
            "Forward returns to the found note"
        );
        // A changed title and order still leave the same session on the trail.
        let mut reordered = notes();
        reordered[0].title = "Last night".into();
        reordered.reverse();
        lookup.navigate(4);
        lookup.set_written(reordered);
        lookup.step(Step::Back);
        assert_eq!(
            note_on_screen(&lookup),
            Some(tonight.clone()),
            "the same note, by identity"
        );
        // Lookup moves between its tile and the side panel and reads the notes again: the note
        // on screen stays on screen, by where it lives (C4 of the step-3 review).
        lookup.set_written(notes());
        assert_eq!(
            note_on_screen(&lookup),
            Some(tonight.clone()),
            "the note read stays open when the notes are read again"
        );

        // Row 17 of the session-cycle design: the held NPC's card is a place on the trail too.
        let tally = || GeneratedCard {
            campaign: Uuid::nil(),
            place: None,
            npc: crate::npc_generator::Generated {
                name: "Tally".into(),
                attributes: Default::default(),
            },
            sources: Vec::new(),
            problems: Vec::new(),
        };
        lookup.held.hold(tally());
        lookup.show_now(Landing::Card);
        assert_eq!(lookup.showing(), Showing::Generated);
        lookup.step(Step::Back);
        assert_eq!(
            note_on_screen(&lookup),
            Some(tonight.clone()),
            "Back from the card returns to the found note"
        );
        lookup.step(Step::Forward);
        assert_eq!(
            lookup.showing(),
            Showing::Generated,
            "Forward returns to the card"
        );
        // An entry that opens takes the card's place under the NPC's row; the NPC stays held,
        // and Back returns to its card.
        lookup.open_position(5);
        assert_eq!(lookup.showing(), Showing::Entry(5));
        assert!(lookup.held.is_held());
        lookup.step(Step::Back);
        assert_eq!(lookup.showing(), Showing::Generated);
        lookup
            .reader
            .choose_link(lookup.index.as_ref().unwrap(), vec![0, 1], "Twin", None);
        assert!(!lookup.generated_on_screen());
        assert!(!lookup.can_step(Step::Forward));
        assert!(!lookup.can_return_to_tab());
        lookup.step(Step::Back);
        assert!(lookup.generated_on_screen());
        lookup.step(Step::Forward);
        // The entry on screen, chosen again, is no new step.
        let index = lookup.index.clone().unwrap();
        lookup.preview_result(&index, Hit::Entry(5), None);
        assert_eq!(lookup.showing(), Showing::Entry(5));
        assert_eq!(
            lookup.trail.peek(Step::Back).map(|visit| &visit.shown),
            Some(&Shown::Card)
        );
        // A card no longer held cannot be shown: Back drops it and stays.
        lookup.held.end(HeldEnd::Discarded);
        lookup.step(Step::Back);
        assert_eq!(lookup.showing(), Showing::Entry(5));
        lookup.held.hold(tally());

        // Only a change of the notes replaces the snapshot.
        lookup.reading_written = Some(0);
        let revision = lookup.written_revision();
        lookup.toggle();
        lookup.toggle();
        assert_eq!(lookup.written_revision(), revision);
        assert_eq!(lookup.showing(), Showing::Written(0));
        lookup.set_written(Vec::new());
        assert_eq!((lookup.current, lookup.reading_written), (Some(5), None));
        assert!(lookup.trail.peek(Step::Back).is_some() && lookup.held.is_held());
        // Ctrl+T and Ctrl+T again, with Lookup open, give back the found note. The shell passes
        // the notes in when Lookup asks for them, in the same frame.
        lookup.set_written(notes());
        lookup.reading_written = Some(0);
        lookup.toggle_trackers();
        lookup.toggle_trackers();
        assert_eq!((lookup.current, lookup.reading_written), (Some(5), Some(0)));
        // Round 29 FL4: the title line's open button takes the entry on screen. Under the found
        // note, `current` is still an earlier entry; the button must not open it.
        assert_eq!(lookup.showing(), Showing::Written(0));
        assert!(
            lookup.open_target(&index).is_none(),
            "a found note on screen offers no open button for the entry under it"
        );
        lookup.reading_written = None;
        assert_eq!(
            lookup.open_target(&index).map(|item| item.entry.id),
            Some(index.items[5].entry.id),
            "the entry on screen opens"
        );
        lookup.generated_shown = true;
        assert!(
            lookup.open_target(&index).is_none(),
            "the held NPC's card on screen offers no open button for the entry under it"
        );

        // Review of 1f560778: the typed best match goes through the trail too. Open A, then B,
        // then TYPE words whose best match is a found note: Back returns to B, Forward to the
        // note. The words go into the search field as the panel gives them (`set_query`).
        lookup.held.end(HeldEnd::Discarded);
        lookup.set_written(vec![Written {
            title: "Qorvax Landing".into(),
            detail: "Session".into(),
            text: "The pier at Qorvax".into(),
            place: WrittenIn::Session(Uuid::from_u128(9)),
        }]);
        lookup.navigate(6);
        lookup.navigate(7);
        for typed in ["qorvax", "qorvax landing"] {
            lookup.set_query(typed);
        }
        assert_eq!(
            lookup.showing(),
            Showing::Written(0),
            "typing opened the note"
        );
        lookup.step(Step::Back);
        assert_eq!(
            lookup.showing(),
            Showing::Entry(7),
            "Back from the typed match returns to B, once for the whole search"
        );
        lookup.step(Step::Forward);
        assert_eq!(lookup.showing(), Showing::Written(0));

        // Review of 8560c943: the first match is the entry already on screen. Open A, then the
        // World note B `Qorvax`; type `qorvax` (B stays), then ` landing`: the found note
        // `Qorvax Landing` opens, and Back returns to B, not A.
        let b_id = Uuid::from_u128(77);
        let (_dir, campaign) =
            campaign_with(&[("NPCs/Qorvax.md", &entry_note(b_id, "Qorvax", "  type: npc"))]);
        let index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        let b = index.position(b_id).unwrap();
        let a = (0..index.items.len()).find(|&at| at != b).unwrap();
        lookup.index = Some(index);
        lookup.query.clear();
        lookup.navigate(a);
        lookup.navigate(b);
        lookup.library_draft = true;
        assert_eq!(lookup.open_action_label(), Some("Open in World"));
        assert_eq!(lookup.open_reason(), None);
        lookup.library_draft = false;
        lookup.set_query("qorvax");
        assert_eq!(
            lookup.showing(),
            Showing::Entry(b),
            "B is the best match of `qorvax` and stays on screen"
        );
        lookup.set_query("qorvax landing");
        assert_eq!(
            lookup.showing(),
            Showing::Written(0),
            "the found note opened"
        );
        // #979: the found note's title and the entry's name, in another case, are no new name;
        // a name nothing has is one.
        let campaign_was = lookup.campaign.replace(campaign.clone());
        assert_eq!(lookup.new_name(), None, "the found note has the name");
        lookup.set_query("Qorvax");
        assert_eq!(lookup.new_name(), None, "the entry has the name");
        lookup.set_query("Qorvax Pier");
        assert_eq!(lookup.new_name().as_deref(), Some("Qorvax Pier"));
        lookup.set_query("qorvax landing");
        lookup.campaign = campaign_was;
        lookup.step(Step::Back);
        assert_eq!(
            lookup.showing(),
            Showing::Entry(b),
            "Back returns to B, not A"
        );
        lookup.step(Step::Forward);
        assert_eq!(lookup.showing(), Showing::Written(0));

        // Review of 604dd023: keyboard deletion that empties the query ends the typing group,
        // as Clear does. C stays on screen; a new search that opens D records C.
        lookup.set_written(vec![
            Written {
                title: "Qorvax Landing".into(),
                detail: "Session".into(),
                text: "The pier at Qorvax".into(),
                place: WrittenIn::Session(Uuid::from_u128(9)),
            },
            Written {
                title: "Veldrin Tower".into(),
                detail: "Session".into(),
                text: "The tower at Veldrin".into(),
                place: WrittenIn::Session(Uuid::from_u128(10)),
            },
        ]);
        lookup.query.clear();
        lookup.navigate(a);
        lookup.navigate(b);
        for typed in ["qorvax", "qorvax landing"] {
            lookup.set_query(typed);
        }
        assert_eq!(lookup.showing(), Showing::Written(0), "C opened");
        // Select all and Backspace: the field's words become empty.
        lookup.set_query("");
        assert_eq!(lookup.showing(), Showing::Written(0), "C stays");
        lookup.set_query("veldrin tower");
        assert_eq!(lookup.showing(), Showing::Written(1), "D opened");
        lookup.step(Step::Back);
        assert_eq!(
            lookup.showing(),
            Showing::Written(0),
            "Back returns to C, where the new search started"
        );
        // Returning to D restores its search. Ctrl+K exposes the list, so Back
        // from a link must restore that open list as well as its selected row.
        lookup.step(Step::Forward);
        assert_eq!(lookup.query(), "veldrin tower");
        lookup.refresh_matches();
        assert_eq!(lookup.highlighted(), Some(0));
        assert!(!lookup.results_shown());
        lookup.take_keyboard();
        assert!(lookup.results_shown());
        lookup.open_position(a);
        lookup.step(Step::Back);
        lookup.refresh_matches();
        assert_eq!(lookup.query(), "veldrin tower");
        assert!(lookup.results_shown());
        assert!(lookup.result_row(0).unwrap().selected);
        assert_eq!(lookup.showing(), Showing::Written(1));
        lookup.take_keyboard();
        let previous = lookup.results();
        lookup.set_query("fire");
        assert!(lookup.result_count() > 2);
        assert!(
            !previous.open(&mut lookup, 0),
            "an old click cannot open a new row"
        );
        let results = lookup.results();
        results.preview(&mut lookup, 1);
        results.preview(&mut lookup, 2);
        let chosen = lookup.showing();
        lookup.step(Step::Back);
        assert_eq!(lookup.showing(), Showing::Written(1));
        assert_eq!(lookup.query(), "veldrin tower");
        lookup.step(Step::Forward);
        lookup.refresh_matches();
        assert_eq!(lookup.showing(), chosen);
        assert_eq!(lookup.highlighted(), Some(2));
    }

    #[test]
    fn opening_an_entry_from_elsewhere_clears_the_old_search() {
        let mut lookup = Lookup::default();
        lookup.set_query("captain varra");
        lookup.open_id(Uuid::new_v4());
        assert!(lookup.query.is_empty());
    }

    #[test]
    fn bold_words_open_a_unique_note_and_search_missing_or_ambiguous_names() {
        let (_dir, campaign) = campaign_with(&[
            ("NPCs/Docket.md", "The clerk.\n\n## Ledger\n\nHis book.\n"),
            ("A/Twin.md", "One.\n"),
            ("B/Twin.md", "Two.\n"),
            ("Places/Room.md", "A room.\n\n## 3\n\nThe third.\n"),
            ("Places/Room #3.md", "The third room.\n"),
        ]);
        let index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        let op = filters::Op::Mentions;
        assert_eq!(
            index.filter_target(op, "Twin"),
            None,
            "the title alone does not choose between twins"
        );
        let found = index.filter_options(op).find("twin", &[]);
        let choices = op.rows(&index, &found, 0..found.len(), "twin");
        let mut paths = choices
            .iter()
            .map(|choice| {
                let resolved = index
                    .filter_target(op, &choice.value)
                    .map(|at| index.items[at].entry.path.as_str());
                (choice.value.as_str(), choice.detail.as_deref(), resolved)
            })
            .collect::<Vec<_>>();
        paths.sort_unstable();
        assert_eq!(
            paths,
            ["A/Twin.md", "B/Twin.md"].map(|path| (path, Some(path), Some(path))),
            "each choice shows and resolves the exact path it inserts"
        );
        let mut lookup = Lookup {
            index: Some(index.clone()),
            ..Default::default()
        };
        // A bold name is its whole words: **Room #3** is the note `Room #3`, not `Room` at a
        // heading.
        lookup.open_words("Room #3");
        assert_eq!(
            lookup.current,
            index.position(world::note_id("Places/Room #3.md")),
            "a bold name with a # opens the note of that whole name"
        );
        // #1172: a plan's or a session note's link goes by the one link rule (`note_link`), as
        // in World and Lookup: a heading's name alone and a part of a name open nothing, and a
        // name that two notes have is a choice.
        // A link's whole words name a note first, then the note and heading (#1172, P1): from a
        // session (its card and its press), and through `resolve_link`, which World's reader
        // and Lookup follow. With no note of that name, the words split at `#`.
        let room3 = world::note_id("Places/Room #3.md");
        let room = world::note_id("Places/Room.md");
        assert!(
            matches!(index.resolve_link("Room #3", None), Go::Item(at, None) if index.items[at].entry.id == room3),
            "[[Room #3]] opens the note Room #3"
        );
        assert!(
            matches!(index.note_link("Room #3", None), card::Destination::Object { id, .. } if id == room3),
            "a session card of [[Room #3]] shows the note Room #3"
        );
        lookup.current = None;
        assert!(lookup.open_destination(&card::Destination::of_link(Some(&*index), "Room #3")));
        assert_eq!(
            lookup.current,
            index.position(room3),
            "a session link opens Room #3"
        );
        assert!(
            matches!(index.resolve_link("Room#3", None), Go::Item(at, Some(heading)) if index.items[at].entry.id == room && heading == "3"),
            "[[Room#3]] opens heading 3 of Room"
        );
        assert!(lookup.open_destination(&card::Destination::of_link(Some(&*index), "docket")));
        assert_eq!(
            lookup.current,
            index.position(world::note_id("NPCs/Docket.md"))
        );
        assert!(
            !lookup.open_destination(&card::Destination::of_link(Some(&*index), "Ledger")),
            "a heading's name alone opens nothing"
        );
        assert!(
            !lookup.open_destination(&card::Destination::of_link(Some(&*index), "dock")),
            "a part of a name opens nothing"
        );
        assert!(
            lookup.open_destination(&card::Destination::of_link(Some(&*index), "Twin")),
            "a name that two notes have is a choice"
        );
        lookup.set_query("old search");
        lookup.open_words("docket");
        assert!(lookup.open);
        assert!(lookup.query.is_empty());
        assert!(!lookup.results_open);
        assert_eq!(
            lookup.current,
            index.position(world::note_id("NPCs/Docket.md"))
        );
        for words in ["Twin", "Unknown name"] {
            lookup.open_words(words);
            assert!(lookup.open && lookup.results_open);
            assert_eq!(lookup.query(), words);
        }
        // Both words occur in the Trinkets table, on separate rows.
        assert_eq!(index.items[lookup.current.unwrap()].entry.name, "Trinkets");
        const MISSING: &str = "Unknown Zyxthraal";
        lookup.open_words(MISSING);
        assert_eq!(lookup.match_count(), 0);
        // A missing name is one search, as typed: words that find nothing leave no entry on
        // screen under them.
        assert_eq!(
            lookup.current, None,
            "a link to a missing note shows no old entry"
        );
        // What the search left stays on Back's trail: no empty place joins it.
        lookup.step(Step::Back);
        assert_eq!(
            lookup.current,
            index.position(world::note_id("NPCs/Docket.md")),
            "Back after a search that found nothing returns to the entry it left"
        );
        // Moving from Trackers to Lookup does not replace the previous search.
        lookup.set_query("docket");
        lookup.toggle_trackers();
        assert!(lookup.on_trackers());
        lookup.take_keyboard();
        assert_eq!(lookup.query(), "docket");
        lookup.set_query(MISSING);
        assert!(!lookup.on_trackers() && lookup.results_open);
        assert_eq!(lookup.query(), MISSING);
        assert_eq!(
            lookup.current, None,
            "a search after leaving Trackers that finds nothing shows no old entry"
        );
        // A missing name searches at once in a Lookup that has read no found notes yet (a
        // World link followed before Lookup opened): the found notes' empty index is made as
        // any other and finds nothing.
        for (words, least) in [("Twin", 2), ("Unknown name", 1), (MISSING, 0)] {
            let mut fresh = Lookup {
                index: Some(index.clone()),
                ..Default::default()
            };
            fresh.open_words(words);
            assert_eq!(fresh.refresh_matches(), words.to_lowercase());
            assert!(
                fresh.match_count() >= least,
                "{words:?} finds its notes: {}",
                fresh.match_count()
            );
        }
    }

    #[test]
    fn copied_world_notes_stay_visible_in_world_and_lookup() {
        let id = Uuid::new_v4();
        let before = entry_note(id, "Rook", "  type: npc");
        let creature = crate::library::note_text("Guard", "creature", None);
        let (dir, campaign) = campaign_with(&[
            ("Rook.md", &before),
            ("Rook copy.md", &before),
            ("Guard.md", &creature),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let guard = index
            .items
            .iter()
            .find(|item| item.entry.path == "Guard.md")
            .unwrap();
        assert_eq!(guard.subtitle, "Creature · CR 1");
        assert!(
            !guard.result_detail().contains("note"),
            "FD6-neighbour: creature result wording stays unchanged"
        );
        let builtin = |name: &str| {
            index
                .items
                .iter()
                .find(|item| item.is_builtin() && item.entry.name == name)
                .expect("a built-in entry")
                .result_detail()
        };
        assert!(
            builtin("Guard").ends_with(" · SRD")
                && guard.result_detail().ends_with(" · Campaign")
                && !builtin("Fireball").contains("SRD"),
            "only a built-in name shared with another source needs the SRD mark"
        );
        assert_eq!(index.duplicate_world.len(), 2);
        for item in index.items.iter().filter(|item| item.entry.name == "Rook") {
            assert_eq!(
                item.subtitle,
                format!("NPC · {} Same note in two files", icons::WARN)
            );
            assert!(!item.subtitle.contains(&item.entry.path));
            assert!(
                item.result_detail().contains(&item.entry.path),
                "Duplicate search results still need their paths to tell them apart"
            );
        }
        assert_eq!(
            index.world_groups("").values().map(Vec::len).sum::<usize>(),
            2
        );
        assert_eq!(
            index
                .items
                .iter()
                .filter(|item| item.entry.name == "Rook")
                .count(),
            2
        );
        assert!(index.errors.iter().any(|error| {
            error.contains("These two files claim to be the same entry: Rook copy.md and Rook.md.")
        }));
        assert!(index.position(id).is_none());
        assert!(
            matches!(index.follow("Rook", &index.items[index.world[0]]), Go::Many(positions, _) if positions.len() == 2)
        );
        std::fs::write(dir.path().join("Guard copy.md"), &creature).unwrap();
        let copied = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let guards: Vec<_> = copied
            .items
            .iter()
            .filter(|item| ["Guard.md", "Guard copy.md"].contains(&item.entry.path.as_str()))
            .collect();
        assert_eq!(guards.len(), 2);
        for guard in &guards {
            assert_eq!(
                guard.subtitle,
                format!("Creature · CR 1 · {} Same entry in two files", icons::WARN)
            );
            // A link to a heading of its own note (`[[#Ford]]`) stays in the file it is written
            // in, though the index finds the id in only one of the two files.
            let to = copied.note_link("#Ford", Some(&NoteFile::of(&guard.entry)));
            assert!(
                matches!(&to, card::Destination::Object { path, heading: Some(heading), .. }
                    if *path == guard.entry.path && heading == "Ford"),
                "{}: {to:?}",
                guard.entry.path
            );
        }
        std::fs::remove_file(dir.path().join("Guard copy.md")).unwrap();
        std::fs::write(dir.path().join("Rook third.md"), &before).unwrap();
        assert_eq!(
            ContentIndex::load(&[], Some(&campaign))
                .unwrap()
                .duplicate_world
                .len(),
            3
        );
    }

    fn campaign_with(notes: &[(&str, &str)]) -> (tempfile::TempDir, Campaign) {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in notes {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        (dir, campaign)
    }

    /// Every table of an index, each as one comparable text by its name: the items as the
    /// index made them, the maps in order, the word and fact postings as what they find. What
    /// belongs to one index alone (its generation, its caches, an item's revision) is left out.
    fn tables(index: &ContentIndex) -> Vec<(&'static str, Vec<String>)> {
        fn sorted<K: Ord + std::fmt::Debug, V: std::fmt::Debug>(
            map: impl IntoIterator<Item = (K, V)>,
        ) -> Vec<String> {
            map.into_iter()
                .collect::<BTreeMap<K, V>>()
                .into_iter()
                .map(|row| format!("{row:?}"))
                .collect()
        }
        fn one(text: String) -> Vec<String> {
            vec![text]
        }
        // Every field by name: a new one does not compile until it is compared here or named
        // as one that belongs to one index alone.
        let ContentIndex {
            campaign,
            timeline_folder,
            modules,
            items,
            locations,
            link_generation: _,
            changed_links: _,
            usable,
            package_owners,
            spelling,
            by_id,
            by_key,
            key_files,
            id_files,
            spells,
            creatures,
            files,
            link_names,
            by_lower,
            // What belongs to one index alone: its number, what changed before it, its caches,
            // and the stamps of its reads (the stamp test checks those).
            generation: _,
            change: _,
            spell_cache: _,
            loot: _,
            files_seen: _,
            // Made from the notes' names, places and groups, which a patch keeps (`identity`).
            mention_matcher: _,
            appended: _,
            // Made from the notes' names, paths and types, which a patch keeps; a patch shares
            // it (`copy_for_change`).
            world_lists: _,
            images,
            world,
            mentions,
            groups,
            members,
            inside,
            residents,
            relationships,
            history,
            place_loop,
            place_loops,
            errors,
            // Compared through what a page reads of them, below.
            link_problems: _,
            note_faults: _,
            broken_world,
            duplicate_world,
            shared_world_names,
            session_names,
            words,
            letters: _,
            body_letters: _,
            short_names: _, // Compared via search_best in the search tests.
            link_words: _,  // Compared through link_words() below.
            bodies: _,
            sections,
            world_words,
            world_facets,
            world_facts,
            world_counts,
            world_choices,
            exact_names,
            world_checks,
            stories,
        } = index;
        let link_problems: BTreeMap<usize, Option<&str>> = index
            .world
            .iter()
            .map(|&at| (at, index.link_problem_words(at)))
            .collect();
        let faults = index.note_faults();
        let mut errors = errors.clone();
        // The order of the errors is the order the files were read in, which says nothing.
        errors.sort();
        vec![
            ("spelling", one(format!("{:?}", spelling.sorted()))),
            (
                "items",
                items
                    .iter()
                    .map(|item| {
                        format!(
                            "{:?}",
                            (
                                {
                                    // The fields by value: a load packs them, a change does not.
                                    let entry = &item.entry;
                                    format!(
                                        "{:?}",
                                        (
                                            (
                                                &entry.path,
                                                entry.id,
                                                &entry.key,
                                                &entry.name,
                                                &entry.kind
                                            ),
                                            &*entry.fields,
                                            &*entry.body,
                                            entry.body_line,
                                            (
                                                &entry.inventory,
                                                &entry.inventory_containers,
                                                &entry.flags
                                            ),
                                        )
                                    )
                                },
                                &item.lower,
                                &item.subtitle,
                                &item.owner,
                                (item.private, item.builtin, item.from_sheet),
                                item.section.label(),
                                &item.source,
                                item.duplicate_identity,
                                item.lower_body.as_str(),
                                item.mention_end,
                                &item.lines,
                                item.source_text,
                            )
                        )
                    })
                    .collect::<Vec<_>>(),
            ),
            ("campaign", one(format!("{:?} {:?}", campaign, modules))),
            ("timeline_folder", one(format!("{timeline_folder:?}"))),
            (
                "usable",
                one(format!(
                    "{:?}",
                    usable.as_ref().map(|u| u.iter().collect::<BTreeSet<_>>())
                )),
            ),
            ("locations", sorted(locations.iter())),
            ("package_owners", sorted(package_owners.iter())),
            ("by_id", sorted(by_id.iter())),
            ("by_key", sorted(by_key.iter())),
            ("key_files", sorted(key_files.iter())),
            ("id_files", sorted(id_files.iter())),
            ("spells", one(format!("{:?} {:?}", spells, creatures))),
            ("files", sorted(files.iter())),
            ("link_names", sorted(link_names.iter())),
            ("by_lower", sorted(by_lower.iter())),
            ("images", one(format!("{:?}", images))),
            ("world", one(format!("{:?}", world))),
            ("mentions", sorted(mentions.iter())),
            ("groups", sorted(groups.iter())),
            ("members", sorted(members.iter())),
            ("inside", sorted(inside.iter())),
            ("residents", sorted(residents.iter())),
            ("relationships", one(format!("{relationships:?}"))),
            ("history", sorted(history.iter())),
            (
                "place_loop",
                sorted(place_loop.iter())
                    .into_iter()
                    .chain(one(format!("{:?}", place_loops)))
                    .collect(),
            ),
            ("errors", one(format!("{errors:?}"))),
            ("link_problems", one(format!("{link_problems:?}"))),
            (
                "note_faults",
                one(format!(
                    "{:?} {:?} {}",
                    index
                        .world
                        .iter()
                        .map(|&at| faults.of_note(at))
                        .collect::<Vec<_>>(),
                    faults.listed().collect::<Vec<_>>(),
                    faults.notes()
                )),
            ),
            (
                "broken_world",
                one(format!("{:?} {:?}", broken_world, duplicate_world)),
            ),
            (
                "shared_world_names",
                one(format!(
                    "{:?}",
                    shared_world_names.iter().collect::<BTreeSet<_>>()
                )),
            ),
            ("session_names", sorted(session_names.iter())),
            ("words", words.postings()),
            ("link_words", index.link_words().postings()),
            ("sections", sorted(sections.iter())),
            ("world_words", world_words.postings()),
            ("world_facets", one(format!("{:?}", world_facets))),
            (
                "world_facts",
                world_facts
                    .postings()
                    .iter()
                    .map(|row| format!("{row:?}"))
                    .collect(),
            ),
            ("world_counts", one(format!("{:?}", world_counts.choices()))),
            ("world_choices", one(format!("{:?}", world_choices))),
            ("world_checks", one(format!("{world_checks:?}"))),
            ("stories", one(format!("{stories:?}"))),
            (
                "exact_names",
                one(format!("{:?}", exact_names.iter().collect::<BTreeSet<_>>())),
            ),
        ]
    }

    fn fen_book() -> (tempfile::TempDir, [Module; 1]) {
        let shelf = tempfile::tempdir().unwrap();
        let book = Uuid::new_v4();
        std::fs::write(
            shelf.path().join("Package.md"),
            splat::content::formats::fixture(
                "Package.md",
                &format!(
                    "splat_id: {book}\nsplat_kind: package\nsplat_name: Fen Book\nsplat_namespace: fen_book\n"
                ),
                "\n# Fen Book\n",
            )
            .expect("schema-2 fixture"),
        )
        .unwrap();
        std::fs::create_dir(shelf.path().join("Creatures")).unwrap();
        let modules = [Module {
            id: book,
            name: "Fen Book".into(),
            path: shelf.path().to_owned(),
        }];
        (shelf, modules)
    }

    /// A Splat World note's file.
    fn world_file(id: Uuid, name: &str, world: &str, body: &str) -> String {
        splat::content::formats::fixture(
            "World.md",
            &format!(
                "splat_id: {id}\nsplat_kind: world\nsplat_name: {name}\nsplat_world:\n{world}"
            ),
            body,
        )
        .expect("schema-2 fixture")
    }

    #[test]
    fn a_changed_world_note_is_followed_as_a_load_reads_it() {
        let (mill, ferry, rook, raid, vell) = (
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
        );
        let mill_file = |body: &str| {
            world_file(
                mill,
                "Old Mill",
                "  type: location\n  status: Ruined\n",
                body,
            )
        };
        let rook_file = |name: &str, fields: &str| {
            world_file(
                rook,
                name,
                &format!("  type: npc\n{fields}"),
                "Rook keeps the mill.\n",
            )
        };
        // Two events with a fault each (a place that no note has), so a date that moves one
        // moves its row in the menu of faults.
        let raid_file = |when: &str, relations: &str| {
            world_file(
                raid,
                "Raid",
                &format!("  type: event\n  when: {when}\n  in: '[[Lost Pier]]'\n{relations}"),
                "Smugglers raid the [[Old Mill]] and the Ferry.\n",
            )
        };
        let storm = world_file(
            Uuid::new_v4(),
            "Storm",
            "  type: event\n  when: 5 years ago\n  in: '[[Drowned Road]]'\n",
            "A storm floods the road.\n",
        );
        let vell_file = |body: &str| {
            splat::content::formats::fixture(
                "World.md",
                &format!(
                    "splat_id: {vell}\nsplat_kind: world\nsplat_name: Vell\nsplat_requires:\n  - '[[Missing Book]]'\nsplat_world:\n  type: npc\n"
                ),
                body,
            )
            .expect("schema-2 fixture")
        };
        // A package's keyed creature that the campaign has not chosen: a stat block that names
        // it makes it usable (`usable`).
        let (shelf, modules) = fen_book();
        let book = modules[0].id;
        std::fs::write(
            shelf.path().join("Gazette.md"),
            splat::content::formats::fixture(
                "Gazette.md",
                &format!("splat_id: {}\nsplat_kind: reference\nsplat_name: Fen Gazette\nsplat_reference: {{source: Fen, category: Places, executable: false}}\n", Uuid::new_v4()),
                "The **Vyrthfen** lies beyond [Kyrrath](zzurl). `zzcode` [[Rook#Brdgezz]] [[Rook|Vyrrax]]",
            ).unwrap(),
        ).unwrap();
        let creature_key = "fen_book:creatures/bog-beast";
        std::fs::write(
            shelf.path().join("Creatures/Bog Beast.md"),
            splat::content::formats::fixture(
                "Fixture.md",
                &format!(
                    "splat_id: {}\nsplat_kind: creature\nsplat_key: {creature_key}\nsplat_name: Bog Beast\nsplat_creature: {{}}\n",
                    Uuid::new_v4()
                ),
                "",
            )
            .expect("schema-2 fixture"),
        )
        .unwrap();
        let encounter = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter\nsplat_name: Ford\n---\n\n# Ford\n",
            Uuid::new_v4()
        );
        let harbour = |front: &str, body: &str| format!("---\n{front}---\n# Harbour\n\n{body}");
        let session_id = Uuid::new_v4();
        let session = |title: &str, words: &str| {
            format!(
                "---\nsession_id: {session_id}\nsession_title: {title}\nsession_date: 2026-01-01\nsession_number: 1\n---\n\n## What happened\n\n{words}\n"
            )
        };
        let (_dir, campaign) = campaign_with(&[
            (
                "Sessions/Session 1.md",
                &session("Crossing", "[[Rook]] left at dusk."),
            ),
            (
                "Locations/Old Mill.md",
                &mill_file("The smugglers hide crates. See [[Ferry]].\n"),
            ),
            (
                "Locations/Ferry.md",
                &world_file(
                    ferry,
                    "Ferry",
                    "  type: location\n",
                    "A boat crosses here.\n",
                ),
            ),
            (
                "NPCs/Rook.md",
                &rook_file("Rook", "  status: Missing\n  in: '[[Old Mill]]'\n"),
            ),
            ("Events/Raid.md", &raid_file("3 years ago", "")),
            ("Events/Storm.md", &storm),
            ("Encounters/Ford.md", &encounter),
            ("NPCs/Vell.md", &vell_file("Vell sells maps.\n")),
            (
                "Notes/Harbour.md",
                &harbour(
                    "tags: [harbour]\n",
                    "Boats. Rook drinks here.\n\n## Docks\n\nWet.\n",
                ),
            ),
        ]);
        // The campaign's document: with it the load works out which Library entries the
        // campaign's notes require (`usable`), as a stat block does.
        crate::content_workspace::CampaignDocument::save_metadata(&campaign, None).unwrap();
        let mut index = ContentIndex::load(&modules, Some(&campaign)).unwrap();
        assert!(
            index.spelling.contains("vyrthfen") && index.spelling.contains("kyrrath"),
            "reference pages without a Lookup row"
        );
        assert!(index.spelling.contains("vyrrax") && !index.spelling.contains("brdgezz"));
        assert!(!index.spelling.contains("zzurl") && !index.spelling.contains("zzcode"));
        assert!(
            index.spelling.contains("tremorsense"),
            "built-in reference prose"
        );
        assert!(index.spelling.contains("rook") && index.spelling.contains("harbour"));
        assert!(
            !index.spelling.contains("smugglers"),
            "note prose cannot teach itself"
        );
        // A package save, then an outside change of the same file. Each keeps unrelated
        // entries, even when a campaign has notes with unresolved requirements.
        let beast = "Creatures/Bog Beast.md";
        let beast_file = modules[0].path.join(beast);
        let mill_at = index.position(mill).unwrap();
        for (saved, words) in [(true, "Swims. Zylvark."), (false, "Returns to shore.")] {
            let mut source = std::fs::read_to_string(&beast_file).unwrap();
            source = source.replace("Zylvark.", "");
            source.push_str(words);
            std::fs::write(&beast_file, source).unwrap();
            let next = if saved {
                index
                    .follow_files(&BTreeSet::from([(
                        crate::library::OwnerKey::Package(book),
                        beast.into(),
                    )]))
                    .unwrap()
            } else {
                let previous = Arc::new(index);
                let checked = previous.checked().unwrap();
                index = Arc::try_unwrap(previous).ok().unwrap();
                Arc::try_unwrap(checked).ok().unwrap()
            };
            assert!(
                index.items[mill_at].revision() == next.items[mill_at].revision(),
                "a package edit keeps the mill"
            );
            assert!(
                next.items[next.by_key[creature_key]]
                    .entry
                    .body
                    .contains(words)
            );
            assert_eq!(
                next.spelling.contains("zylvark"),
                saved,
                "package words follow edits"
            );
            for (snapshot, expected) in [(&index, !saved), (&next, saved)] {
                assert_eq!(
                    snapshot
                        .search("zylvark")
                        .contains(&snapshot.by_key[creature_key]),
                    expected,
                    "each snapshot searches its own package prose"
                );
                assert_eq!(
                    snapshot
                        .match_line(snapshot.by_key[creature_key], &["zylvark".into()])
                        .is_some(),
                    expected,
                    "each snapshot previews its own package prose"
                );
            }
            let fresh = ContentIndex::load(&modules, Some(&campaign)).unwrap();
            assert!(
                tables(&next) == tables(&fresh),
                "a package edit agrees with a load"
            );
            index = next;
        }
        let patch = true;
        let load = false;
        for (what, path, text, follows) in [
            (
                "a session's words",
                "Sessions/Session 1.md",
                session("Crossing", "[[Rook]] left at dawn."),
                patch,
            ),
            (
                "a session's mentions and tasks",
                "Sessions/Session 1.md",
                session("Crossing", "- [ ] Find [[Lost Pier]]."),
                patch,
            ),
            (
                "a session's restored words",
                "Sessions/Session 1.md",
                session("Crossing", "[[Rook]] left at dusk."),
                patch,
            ),
            (
                "a session's title",
                "Sessions/Session 1.md",
                session("Departure", "[[Rook]] left at dusk."),
                load,
            ),
            (
                "body words",
                "Locations/Old Mill.md",
                mill_file(
                    "The smugglers stack barrels. See [[Ferry]].\n\n- [ ] Who owns the barrels?\n",
                ),
                patch,
            ),
            (
                "a fact",
                "NPCs/Rook.md",
                rook_file("Rook", "  status: Found\n  in: '[[Old Mill]]'\n"),
                patch,
            ),
            (
                "a participant and a named relationship",
                "Events/Raid.md",
                raid_file(
                    "3 years ago",
                    "  participants: ['[[Rook]]']\n  relationships: ['Prompted [[Storm]]']\n",
                ),
                patch,
            ),
            (
                "a different participant and no named relationship",
                "Events/Raid.md",
                raid_file("3 years ago", "  participants: ['[[Vell]]']\n"),
                patch,
            ),
            (
                "a controller",
                "Locations/Old Mill.md",
                world_file(
                    mill,
                    "Old Mill",
                    "  type: location\n  status: Ruined\n  controlled_by: '[[Rook]]'\n",
                    "The smugglers hide crates.\n",
                ),
                patch,
            ),
            (
                "a tag",
                "Notes/Harbour.md",
                harbour(
                    "tags: [harbour, smugglers]\n",
                    "Boats. Rook drinks here.\n\n## Docks\n\nWet.\n",
                ),
                patch,
            ),
            (
                "a link added",
                "Locations/Old Mill.md",
                mill_file("The smugglers stack barrels. See [[Ferry]] and [[Rook]].\n"),
                patch,
            ),
            (
                "a link removed",
                "Locations/Old Mill.md",
                mill_file("The smugglers stack barrels. Ask [[Rook]].\n"),
                patch,
            ),
            (
                "a heading in a Splat note",
                "Locations/Old Mill.md",
                mill_file("The smugglers stack barrels.\n\n## Cellar\n\nAsk [[Rook]].\n"),
                patch,
            ),
            (
                "a heading in a plain note",
                "Notes/Harbour.md",
                harbour(
                    "tags: [harbour, smugglers]\n",
                    "Boats.\n\n## Docks\n\nWet.\n\n## Market\n\nFish.\n",
                ),
                load,
            ),
            (
                "an empty note",
                "Locations/Ferry.md",
                world_file(ferry, "Ferry", "  type: location\n", ""),
                patch,
            ),
            (
                "a date",
                "Events/Raid.md",
                raid_file("9 years ago", ""),
                load,
            ),
            (
                "a plain note that stops parsing",
                "Notes/Harbour.md",
                harbour(
                    "tags: [harbour\n",
                    "Boats.\n\n## Docks\n\nWet.\n\n## Market\n\nFish.\n",
                ),
                patch,
            ),
            (
                "a plain note that parses again",
                "Notes/Harbour.md",
                harbour(
                    "tags: [harbour]\n",
                    "Boats.\n\n## Docks\n\nWet.\n\n## Market\n\nFish.\n",
                ),
                patch,
            ),
            (
                "a name",
                "NPCs/Rook.md",
                rook_file("Rook Ambry", "  status: Found\n  in: '[[Old Mill]]'\n"),
                load,
            ),
            (
                "a place",
                "NPCs/Rook.md",
                rook_file("Rook Ambry", "  status: Found\n  in: '[[Ferry]]'\n"),
                load,
            ),
            (
                "a body edit in a note with requirements",
                "NPCs/Vell.md",
                vell_file("Vell sells old maps.\n"),
                load,
            ),
            (
                "a stat block chosen",
                "NPCs/Rook.md",
                rook_file(
                    "Rook Ambry",
                    &format!(
                        "  status: Found\n  in: '[[Ferry]]'\n  creature: {{key: {creature_key}}}\n"
                    ),
                ),
                load,
            ),
            (
                "a fact of a note with a stat block",
                "NPCs/Rook.md",
                rook_file(
                    "Rook Ambry",
                    &format!(
                        "  status: Lost\n  in: '[[Ferry]]'\n  creature: {{key: {creature_key}}}\n"
                    ),
                ),
                patch,
            ),
            (
                "a Splat note that stops parsing",
                "Locations/Ferry.md",
                "---\nsplat_schema: 2\nsplat_id: [\n---\n".to_owned(),
                load,
            ),
            (
                "a Splat note that parses again",
                "Locations/Ferry.md",
                world_file(ferry, "Ferry", "  type: location\n", "Back again.\n"),
                load,
            ),
        ] {
            std::fs::write(campaign.path.join(path), text).unwrap();
            // The answers a page asked for already follow the change too.
            let _ = index.note_faults();
            let _ = index.link_problem_words(index.world[0]);
            let followed = index.followed(&BTreeSet::from([path.to_owned()])).unwrap();
            let loaded = ContentIndex::load(&modules, Some(&campaign)).unwrap();
            for ((table, followed), (_, loaded)) in
                tables(&followed).into_iter().zip(tables(&loaded))
            {
                let differs = followed
                    .iter()
                    .zip(&loaded)
                    .find(|(followed, loaded)| followed != loaded);
                assert!(
                    differs.is_none() && followed.len() == loaded.len(),
                    "{what}: the {table} table follows as a load reads it ({} and {} rows): {differs:#?}",
                    followed.len(),
                    loaded.len()
                );
            }
            // The table above is the proof; the step says which way each case went.
            let step = index.follow_step(crate::library::OwnerKey::Campaign(campaign.id), path);
            assert_eq!(
                matches!(step, FollowStep::Patch { .. }),
                follows,
                "{what}: {}",
                match step {
                    FollowStep::FullLoad(why) | FollowStep::ReloadNote { why, .. } => why,
                    FollowStep::Patch { .. } => "followed",
                }
            );
            index = followed;
        }
        // A folder walk ignores symbolic links. A file replaced by one has left the
        // package even if following the link would give the same words as before.
        #[cfg(unix)]
        {
            let other = tempfile::tempdir().unwrap();
            let moved = other.path().join("Beast.md");
            std::fs::rename(&beast_file, &moved).unwrap();
            std::os::unix::fs::symlink(moved, &beast_file).unwrap();
            let checked = Arc::new(index).checked().unwrap();
            assert!(
                !checked.by_key.contains_key(creature_key),
                "a symbolic link is not a package file"
            );
            assert!(
                tables(&checked) == tables(&ContentIndex::load(&modules, Some(&campaign)).unwrap())
            );
        }
    }

    #[test]
    fn backlinks_follow_relative_paths_and_aliases_to_plain_notes() {
        let quay = "Notes/Quay.md";
        let ford = "Places/Old Ford.md";
        let text = "Cross [[../Places/Old Ford|the bridge]].\n\n\
                    Cross [the bridge](../Places/Old%20Ford.md).\n\n\
                    Ask [[Ford Alias|the ferryman]].\n\n\
                    Pass [[Ford Alias]] and [return](../Places/Old%20Ford.md).\n";
        let (dir, campaign) = campaign_with(&[(quay, text)]);
        let load = || ContentIndex::load(&[], Some(&campaign)).unwrap();
        let before = load();
        std::fs::create_dir_all(dir.path().join("Places")).unwrap();
        std::fs::write(
            dir.path().join(ford),
            "---\naliases: [Ford Alias]\n---\n# Old Ford\n",
        )
        .unwrap();
        let reads = ITEMS_MADE.get();
        let updated = before.followed(&BTreeSet::from([ford.to_owned()])).unwrap();
        assert_eq!(ITEMS_MADE.get() - reads, 1, "only read the new note");
        for index in [&updated, &load()] {
            let source = index.at_path(quay).unwrap();
            let target = &index.items[index.at_path(ford).unwrap()];
            assert_eq!(
                index.lines_about(target.entry.id),
                [0, 1, 2, 3].map(|line| Mention {
                    source,
                    line: Some(line)
                }),
                "one backlink for each source paragraph"
            );
            let facts = world::related::related_facts(target, index);
            assert_eq!(facts.from.len(), 1);
            assert!(!facts.from[0].mentions, "show the paragraphs as links");
            assert_eq!(facts.from[0].count, 4);
        }
        std::fs::write(dir.path().join(quay), "The crossing is closed.\n").unwrap();
        let edited = updated
            .followed(&BTreeSet::from([quay.to_owned()]))
            .unwrap();
        assert!(edited.lines_about(world::note_id(ford)).is_empty());
    }

    #[test]
    fn timeline_place_suggestions_include_new_locations_in_world_order() {
        let location = |name| world_file(Uuid::new_v4(), name, "  type: location\n", "A quay.\n");
        let (dir, campaign) = campaign_with(&[
            ("River 1.md", &location("River 1")),
            ("River 3.md", &location("River 3")),
            ("River 4.md", &location("River 4")),
            ("River 5.md", &location("River 5")),
            ("River 10.md", &location("River 10")),
        ]);
        let load = || ContentIndex::load(&[], Some(&campaign)).unwrap();
        let before = load();
        let path = "River 2.md";
        std::fs::write(dir.path().join(path), location("River 2")).unwrap();
        let updated = before.followed(&BTreeSet::from([path.to_owned()])).unwrap();
        assert!(!updated.appended.is_empty());
        for index in [&updated, &load()] {
            assert_eq!(
                index.place_suggestions("river").take(5).collect::<Vec<_>>(),
                ["River 1", "River 2", "River 3", "River 4", "River 5"]
            );
        }
    }

    #[test]
    fn a_created_moved_or_restored_note_agrees_with_a_load() {
        let (place, scout) = (Uuid::new_v4(), Uuid::new_v4());
        let location = |name: &str| {
            world_file(
                place,
                name,
                "  type: location\n  aliases: [Lanternwatch]\n",
                "The [[Scout]] waits here.\n",
            )
        };
        let scout_file = |name: &str| {
            world_file(
                scout,
                "Scout",
                &format!("  type: npc\n  in: '[[{name}]]'\n"),
                &format!("Meet at [[{name}]], also called Lanternwatch.\n"),
            )
        };
        // These names sort after the built-in rules, keeping positions identical, so even
        // the tables that store positions can be compared with a new load.
        let (dir, campaign) = campaign_with(&[
            ("Scout.md", &scout_file("霧城")),
            ("Other.md", "# Other\nOff duty.\n"),
        ]);
        let load = || ContentIndex::load(&[], Some(&campaign)).unwrap();
        let follow = |index: &ContentIndex, paths: &[&str], reads: usize| {
            index.link_words();
            index.note_faults();
            let scans = FAULT_SCANS.get();
            let before = ITEMS_MADE.get();
            let next = index
                .followed(&paths.iter().map(|s| (*s).to_owned()).collect())
                .unwrap();
            assert_eq!(
                ITEMS_MADE.get() - before,
                reads,
                "read changed files only: {paths:?}"
            );
            assert!(!next.notes_moved(), "the file stamps follow {paths:?}");
            assert_eq!(next.note_faults().notes(), next.world.len());
            assert_eq!(FAULT_SCANS.get(), scans, "kept unrelated fault records");
            let fresh = load();
            let past = WrittenNotes::default();
            for key in ["s", "l", "w"] {
                let (hits, _) = past.find(&next, key);
                assert!(
                    hits.iter().eq(past.ranked_hits(&fresh, key)),
                    "updated order for {key} after {paths:?}"
                );
            }
            for ((table, actual), (_, expected)) in tables(&next).into_iter().zip(tables(&fresh)) {
                assert!(
                    actual == expected,
                    "{paths:?} changed {table}: {:?}",
                    actual.iter().zip(&expected).find(|(a, b)| a != b)
                );
            }
            next
        };
        let initial = load();
        let old = "霧城.md";
        std::fs::write(dir.path().join(old), location("霧城")).unwrap();
        let added = follow(&initial, &[old], 1);
        assert!(!initial.names_exactly("lanternwatch"));
        assert!(added.names_exactly("lanternwatch"));
        assert_eq!(added.place_of(scout), added.position(place));
        assert_eq!(
            added.world_lists.places.place(&place),
            Some(0),
            "places come before NPCs"
        );
        let places = &added.world_lists.places;
        let names = places.find("霧", &[]);
        assert_eq!(places.rows(&names, 0..1)[0].key, place);
        assert_eq!(places.position(&names, &place), Some(0));
        assert_eq!(initial.world_lists.places.place(&scout), Some(0));
        assert_eq!(
            added.world_lists.parents.place(&scout),
            None,
            "exclude the NPC from new-note places"
        );
        assert_eq!(
            added.world_lists.parents.place(&place),
            Some(0),
            "offer the new location"
        );
        let new = "霧塔.md";
        std::fs::rename(dir.path().join(old), dir.path().join(new)).unwrap();
        std::fs::write(dir.path().join(new), location("霧塔")).unwrap();
        std::fs::write(dir.path().join("Scout.md"), scout_file("霧塔")).unwrap();
        let moved = follow(&added, &[old, new, "Scout.md"], 2);
        assert!(!moved.names_exactly("霧城"));
        assert_eq!(moved.place_of(scout), moved.position(place));
        std::fs::remove_file(dir.path().join(new)).unwrap();
        let deleted = moved.followed(&BTreeSet::from([new.to_owned()])).unwrap();
        assert!(deleted.position(place).is_none());
        assert_eq!(deleted.place_of(scout), None);
        std::fs::write(dir.path().join(new), location("霧塔")).unwrap();
        let restored = follow(&deleted, &[new], 1);
        let plain = "霧港.md";
        std::fs::write(dir.path().join(plain), "# 霧港\n[[霧塔]]\n").unwrap();
        let with_plain = follow(&restored, &[plain], 1);
        let copy = "Copy.md";
        std::fs::copy(dir.path().join(new), dir.path().join(copy)).unwrap();
        let duplicate = with_plain
            .followed(&BTreeSet::from([copy.to_owned()]))
            .unwrap();
        assert_eq!(duplicate.duplicate_world.len(), 2);
        assert!(duplicate.position(place).is_none());
        std::fs::copy(dir.path().join(new), dir.path().join("Third.md")).unwrap();
        let third = duplicate
            .followed(&BTreeSet::from(["Third.md".into()]))
            .unwrap();
        assert_eq!(third.duplicate_world.len(), 3);
        assert!(third.position(place).is_none());

        // Either file can be the last copy left. Recover the surviving ID, alias and search row.
        // The Scout's place field names the original file, so it needs that path.
        let change = |index: &ContentIndex, path: &str| {
            index.note_faults();
            index.link_words();
            index.followed(&BTreeSet::from([path.to_owned()])).unwrap()
        };
        let remove = |path: &str| std::fs::remove_file(dir.path().join(path)).unwrap();
        let check_survivor = |index: &ContentIndex, path: &str| {
            let at = index
                .position(place)
                .expect("one copy owns the entry again");
            assert_eq!(index.items[at].entry.path, path);
            assert!(index.duplicate_world.is_empty());
            assert_eq!(index.place_of(scout), (path == new).then_some(at));
            assert!(
                matches!(index.resolve_link("Lanternwatch", None), Go::Item(target, _) if target == at)
            );
            assert!(index.search("lanternwatch").contains(&at));
        };
        remove("Third.md");
        let pair = change(&third, "Third.md");
        remove(copy);
        let original = change(&pair, copy);
        check_survivor(&original, new);
        std::fs::copy(dir.path().join(new), dir.path().join(copy)).unwrap();
        let pair = change(&original, copy);
        remove(new);
        let last_copy = change(&pair, new);
        for index in [&last_copy, &load()] {
            check_survivor(index, copy);
        }
    }

    #[test]
    fn creating_a_popular_target_resolves_its_requests_together() {
        use world::checks::REQUESTS_COUNTED;
        let (dir, campaign) = campaign_with(&[]);
        let count = 128;
        for n in 0..count {
            let name = format!("Guard {n}");
            let text = world_file(
                Uuid::new_v4(),
                &name,
                "  type: npc\n  in: '[[霧城]]'\n",
                "Go to [[霧城]].\n",
            );
            std::fs::write(dir.path().join(format!("{name}.md")), text).unwrap();
        }
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let id = Uuid::new_v4();
        let path = "霧城.md";
        std::fs::write(
            dir.path().join(path),
            world_file(id, "霧城", "  type: location\n", "A city gate.\n"),
        )
        .unwrap();
        let made = ITEMS_MADE.get();
        let requests = REQUESTS_COUNTED.get();
        let next = index.followed(&BTreeSet::from([path.to_owned()])).unwrap();
        assert_eq!(ITEMS_MADE.get() - made, 1);
        assert!(REQUESTS_COUNTED.get() - requests <= count);
        assert_eq!(next.mentions_of(id).len(), count);
        assert_eq!(next.contents(id, false).len(), count);
        let fresh = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert_eq!(next.world_checks, fresh.world_checks);
    }

    #[test]
    fn one_create_checks_only_the_notes_that_name_it_at_campaign_scale() {
        let (dir, campaign) = campaign_with(&[("Scout.md", "[[Zorava]]\n")]);
        let mut items: Vec<Item> = (0..100_000)
            .map(|n| entry_item(&format!("Book {n}"), "Library text."))
            .chain((0..19_999).map(|n| note_item(&format!("Place {n}"), "Local detail.")))
            .collect();
        items.push(note_item("Scout", "[[Zorava]]\n"));
        let mut index = index_of(items);
        index.campaign = Some(campaign);
        index.usable = Some(Default::default());
        index.link_words();
        index.world_lists = Arc::new(WorldLists::follow(None, &index));
        for query in ["p", "pl", "pla"] {
            let all = index.search(query);
            assert_eq!(all.len(), 19_999);
            let before = RANKED.get();
            let (hits, total) = index.search_best(query, 8);
            assert!(RANKED.get() - before <= 8, "ranked eight names for {query}");
            assert_eq!(hits, &all[..8]);
            assert_eq!(total, all.len());
        }
        let path = "Zorava.md";
        let place = Uuid::new_v4();
        std::fs::write(
            dir.path().join(path),
            world_file(place, "Zorava", "  type: location\n", "A pier.\n"),
        )
        .unwrap();
        #[cfg(target_os = "linux")]
        let mut watch = {
            let watch = inotify::Inotify::init().unwrap();
            watch
                .watches()
                .add(dir.path(), inotify::WatchMask::ACCESS)
                .unwrap();
            watch
        };
        let made = ITEMS_MADE.get();
        let pages = world::checks::PAGES_CHECKED.get();
        let words = crate::matching::DOCUMENTS_TOKENISED.get();
        let next = index.followed(&BTreeSet::from([path.to_owned()])).unwrap();
        assert_eq!(ITEMS_MADE.get() - made, 1);
        assert_eq!(world::checks::PAGES_CHECKED.get() - pages, 2);
        assert!(crate::matching::DOCUMENTS_TOKENISED.get() - words <= 10);
        assert_eq!(next.mentions_of(place), [119_999]);
        assert_eq!(next.world.len(), 20_001);
        let before = RANKED.get();
        for _ in 0..20 {
            let rows = index.world_files("");
            assert_eq!(
                rows.path(&index, 0).as_deref(),
                Some("Place 0.md"),
                "first blank key"
            );
            assert_eq!(
                rows.position(&index, 119_999),
                Some(19_999),
                "last of 20,000 campaign files"
            );
        }
        let common = index.world_files("p");
        assert_eq!(common.len(), 19_999, "one row per common title");
        assert_eq!(
            common.path(&index, common.len() - 1).as_deref(),
            Some("Place 19998.md"),
            "last common key"
        );
        assert_eq!(
            next.world_files("").at(20_000),
            next.position(place).unwrap(),
            "new last file"
        );
        assert_eq!(
            RANKED.get(),
            before,
            "no full candidate walk for blank or first letter"
        );
        let exact = next.world_files("Zorava");
        assert_eq!(
            exact.at(0),
            next.position(place).unwrap(),
            "the exact title precedes prose"
        );
        #[cfg(target_os = "linux")]
        {
            let mut buf = [0; 16384];
            let files: Vec<_> = watch
                .read_events(&mut buf)
                .unwrap()
                .filter_map(|event| event.name.map(ToOwned::to_owned))
                .collect();
            assert_eq!(files, [std::ffi::OsString::from(path)]);
        }
    }

    #[test]
    fn a_changed_world_note_reads_only_itself() {
        // Notes each named in the next one's text: a change of one note's words reads that
        // note alone, at 20 notes and at 400 (#1168). A load reads every note.
        let mut read = Vec::new();
        for count in [20, 400] {
            let ids: Vec<Uuid> = (0..count).map(|_| Uuid::new_v4()).collect();
            let file = |at: usize, words: &str| {
                world_file(
                    ids[at],
                    &format!("Place {at}"),
                    "  type: location\n  status: Open\n",
                    &format!("{words} Next to Place {}.\n", (at + 1) % count),
                )
            };
            let notes: Vec<(String, String)> = (0..count)
                .map(|at| (format!("Places/Place {at}.md"), file(at, "A quiet place.")))
                .collect();
            let notes: Vec<(&str, &str)> = notes
                .iter()
                .map(|(path, text)| (path.as_str(), text.as_str()))
                .collect();
            let (_dir, campaign) = campaign_with(&notes);
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            // Measure an edit with the same indexes the app builds on load.
            assert!(index.linking_candidates("loud").is_empty());
            let path = "Places/Place 7.md";
            std::fs::write(campaign.path.join(path), file(7, "A loud place.")).unwrap();
            let counts = || {
                (
                    ITEMS_MADE.with(std::cell::Cell::get),
                    TEXTS_READ.with(std::cell::Cell::get),
                    crate::matching::DOCUMENTS_TOKENISED.with(std::cell::Cell::get),
                )
            };
            #[cfg(target_os = "linux")]
            let watched = {
                let watch = inotify::Inotify::init().unwrap();
                watch
                    .watches()
                    .add(campaign.path.join("Places"), inotify::WatchMask::ACCESS)
                    .unwrap();
                watch
            };
            let pages = world::checks::PAGES_CHECKED.get();
            let before = counts();
            let next = index.followed(&BTreeSet::from([path.to_owned()])).unwrap();
            assert_eq!(
                next.linking_candidates("loud"),
                [next.position(ids[7]).unwrap()]
            );
            let after = counts();
            #[cfg(target_os = "linux")]
            {
                let mut watch = watched;
                let mut buf = [0; 16384];
                let files: BTreeSet<_> = watch
                    .read_events(&mut buf)
                    .unwrap()
                    .filter_map(|event| {
                        assert!(!event.mask.contains(inotify::EventMask::Q_OVERFLOW));
                        event.name.map(ToOwned::to_owned)
                    })
                    .collect();
                assert_eq!(
                    files,
                    BTreeSet::from([std::ffi::OsString::from("Place 7.md")]),
                    "only the saved file was read"
                );
            }
            assert_eq!(
                world::checks::PAGES_CHECKED.get() - pages,
                1,
                "only the saved page was checked"
            );
            read.push((after.0 - before.0, after.1 - before.1, after.2 - before.2));
            assert!(
                next.world_words.holding_phrase("loud").contains(
                    &next
                        .world
                        .binary_search(&next.position(ids[7]).unwrap())
                        .unwrap()
                ),
                "the changed words are found"
            );
            assert!(
                index.world_words.holding_phrase("loud").is_empty(),
                "the earlier view keeps its words"
            );
            // An image Splat saved, then removed: the image table follows it alone, no note is
            // read, and an embed finds it at once.
            let image = "Art/map.png";
            std::fs::create_dir_all(campaign.path.join("Art")).unwrap();
            std::fs::write(campaign.path.join(image), b"\x89PNG\r\n\x1a\n").unwrap();
            let before = counts();
            let next = next.followed(&BTreeSet::from([image.to_owned()])).unwrap();
            assert_eq!(counts(), before, "an image reads no note");
            assert!(matches!(next.image(image), world::ImageFound::Found(_)));
            assert!(matches!(next.image("map.png"), world::ImageFound::Found(_)));
            std::fs::remove_file(campaign.path.join(image)).unwrap();
            let next = next.followed(&BTreeSet::from([image.to_owned()])).unwrap();
            assert_eq!(counts(), before, "an image reads no note");
            assert_eq!(next.image("map.png"), world::ImageFound::Missing);
        }
        assert_eq!(
            read[0], read[1],
            "a change reads the same notes at 20 notes and at 400: (items made, texts scanned for mentions, documents split into words) {read:?}"
        );
        assert_eq!(read[0].0, 1, "one item is made again: {read:?}");
    }

    #[test]
    fn a_write_while_a_read_runs_lands_in_the_next_index() {
        // `Lookup::next` owns what the next index must take in. A save that arrives while a
        // follow or a full load is being read waits there, and lands after it (#1168). An
        // outside change is found by the next files check, whatever was followed before it.
        let ids: Vec<Uuid> = (0..5).map(|_| Uuid::new_v4()).collect();
        let file = |at: usize, words: &str| {
            world_file(
                ids[at],
                &format!("Place {at}"),
                "  type: location\n  status: Open\n",
                &format!("{words}\n"),
            )
        };
        let path = |at: usize| format!("Places/Place {at}.md");
        let notes: Vec<(String, String)> = (0..5)
            .map(|at| (path(at), file(at, "A quiet place.")))
            .collect();
        let notes: Vec<(&str, &str)> = notes
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        let (dir, campaign) = campaign_with(&notes);
        let settings = tempfile::tempdir().unwrap();
        let mut campaigns = Campaigns::at(settings.path().join("settings.json"));
        campaigns.open_for_test(&campaign);
        let ctx = StateContext::new();
        let loading = || Lookup {
            campaign: Some(campaign.clone()),
            ..Lookup::default()
        };
        let mut lookup = loading();
        let settle = |lookup: &mut Lookup| {
            lookup.poll(&ctx, &campaigns);
            while lookup.wait_for_load() {
                lookup.poll(&ctx, &campaigns);
            }
            assert_eq!(lookup.next, Changed::Nothing, "nothing is left to take in");
        };
        // Hold the first read until after the link press. Only the latest
        // request should open, and a search or closing the panel cancels it.
        let link = card::Destination::of_link(None, "Place 1");
        assert_eq!(
            card::Destination::of_link(None, "Timeline#^dawn|the oath"),
            card::Destination::Timeline("dawn".into()),
            "an event does not wait for the index"
        );
        assert!(
            lookup.open_destination(&link),
            "a link can open before the first read"
        );
        assert!(lookup.drawn());
        let superseded = lookup.link_visit();
        lookup.open_note_link("Place 2", None, &ctx);
        let visit = lookup.link_visit();
        settle(&mut lookup);
        assert_eq!(
            lookup.current_id(),
            Some(ids[2]),
            "open the last requested link"
        );
        assert_eq!(visit.id(), Some(ids[2]), "Back follows the resolved link");
        assert_eq!(superseded.id(), None);
        let mut sibling = loading();
        crate::markdown_view::send_relative_link(
            &ctx,
            "./Place%204.md".into(),
            Some(NoteFile::new(ids[0], &path(0))),
        );
        sibling.open_destination(&crate::markdown_view::take_destination(&ctx).unwrap());
        settle(&mut sibling);
        assert_eq!(
            sibling.current_id(),
            Some(ids[4]),
            "resolve a sibling after loading"
        );
        let mut missing = loading();
        missing.open_note_link("Place", None, &ctx);
        settle(&mut missing);
        assert_eq!(
            missing.take_focus_search(),
            SearchFocus::Keep,
            "keep typing in the note"
        );
        assert_eq!(missing.current_id(), None, "never open a loose match");
        assert_eq!(missing.query(), "Place");
        for close in [false, true] {
            let mut other = loading();
            other.open_destination(&link);
            if close {
                other.close();
            } else {
                other.set_query("Place 3");
            }
            settle(&mut other);
            assert_ne!(other.current_id(), Some(ids[1]), "cancel the pending link");
            assert_eq!(other.drawn(), !close);
            if !close {
                assert_eq!(other.current_id(), Some(ids[3]), "show the new search");
            }
        }
        // The read in flight has finished reading, and its result is held until the test lets
        // it land: a write after this is certain to be newer than what the read holds.
        let hold = |lookup: &mut Lookup| {
            let (tx, held) = mpsc::channel();
            let running = lookup.pending.replace(held).expect("a read runs");
            let result = running.recv().unwrap();
            move || tx.send(result).unwrap()
        };
        let outside = |at: usize, words: &str| {
            std::fs::write(dir.path().join(path(at)), file(at, words)).unwrap();
        };
        let save = |lookup: &mut Lookup, at: usize, words: &str| {
            std::fs::write(dir.path().join(path(at)), file(at, words)).unwrap();
            lookup.files_written(Changed::note(campaign.id, &path(at)));
        };
        let finds = |lookup: &Lookup, word: &str, at: usize| {
            let index = lookup.index().unwrap();
            let world = index.world.binary_search(&index.position(ids[at]).unwrap());
            index
                .world_words
                .holding_phrase(word)
                .contains(&world.unwrap())
        };
        // Two fast saves of two notes: the second arrives while the first is followed.
        save(&mut lookup, 0, "A loud place.");
        lookup.poll(&ctx, &campaigns);
        let land = hold(&mut lookup);
        save(&mut lookup, 1, "A bright place.");
        lookup.poll(&ctx, &campaigns);
        assert_eq!(
            lookup.next,
            Changed::note(campaign.id, &path(1)),
            "the second save waits for the first"
        );
        land();
        settle(&mut lookup);
        assert!(finds(&lookup, "loud", 0), "the first save landed");
        assert!(finds(&lookup, "bright", 1), "the second save landed");
        // A sync changes note 3 before the DM saves note 0, and note 4 after the save was read.
        // The patch reads note 0 alone; the next files check follows 3 and 4.
        outside(3, "A windy place, far from the road.");
        save(&mut lookup, 0, "A loud place again.");
        lookup.poll(&ctx, &campaigns);
        let land = hold(&mut lookup);
        outside(4, "A misty place, far from the road.");
        land();
        settle(&mut lookup);
        assert!(
            !finds(&lookup, "windy", 3),
            "the patch reads only the saved note"
        );
        lookup.check_files();
        settle(&mut lookup);
        assert!(
            finds(&lookup, "windy", 3),
            "the files check follows a note changed before the patch"
        );
        assert!(
            finds(&lookup, "misty", 4),
            "the files check follows a note changed after the patch read"
        );
        // A save during a full load waits for it, and is followed in the index it makes.
        lookup.refresh();
        lookup.poll(&ctx, &campaigns);
        let land = hold(&mut lookup);
        save(&mut lookup, 2, "A cold place.");
        lookup.poll(&ctx, &campaigns);
        assert_eq!(lookup.next, Changed::note(campaign.id, &path(2)));
        land();
        settle(&mut lookup);
        assert!(finds(&lookup, "cold", 2), "the save during the load landed");
        // A first rename after a save must use the changed note.
        let index = lookup.index().unwrap();
        #[cfg(feature = "test-support")]
        assert!(index.link_words.get().is_none());
        assert_eq!(
            index.linking_candidates("cold"),
            [index.position(ids[2]).unwrap()]
        );
        let load = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert!(
            tables(&index) == tables(&load),
            "the index after the saves is the one a load of the files makes"
        );
    }

    fn entry_note(id: Uuid, name: &str, world: &str) -> String {
        world_file(id, name, &format!("{world}\n"), "")
    }

    #[test]
    fn moved_world_entries_keep_stat_block_place_and_npc_ids() {
        let npc = Uuid::new_v4();
        let place = Uuid::new_v4();
        let block = crate::library::note_text("Guard", "creature", None);
        let block_id = crate::content_workspace::note_id(&block).unwrap();
        let guard = |id, name, body| {
            world_file(
                id,
                name,
                &format!("  type: npc\n  in: {{id: {place}}}\n  creature: {{id: {block_id}}}\n"),
                body,
            )
        };
        let npc_text = guard(npc, "Rook", "Nightwatch at the west gate.");
        let twin = Uuid::new_v4();
        let place_text = entry_note(place, "Watch House", "  type: location");
        let (_dir, campaign) = campaign_with(&[
            ("Rook.md", &npc_text),
            ("Marl.md", &guard(twin, "Marl", "Nightwatch at the pier.")),
            ("Watch House.md", &place_text),
            ("Guard.md", &block),
        ]);
        std::fs::create_dir(campaign.path.join("Moved")).unwrap();
        for file in ["Rook.md", "Watch House.md", "Guard.md"] {
            std::fs::rename(
                campaign.path.join(file),
                campaign.path.join("Moved").join(file),
            )
            .unwrap();
        }
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(npc).unwrap()];
        assert_eq!(item.entry.path, "Moved/Rook.md");
        assert_eq!(index.items[index.place_of(npc).unwrap()].entry.id, place);
        let block_at = index
            .position(block_id)
            .expect("the moved stat block still exists");
        assert_eq!(
            index.position_of(&splat::content::Reference::Id(block_id)),
            Some(block_at)
        );
        let catalogue = crate::content_workspace::Catalogue::load(&[], Some(&campaign)).unwrap();
        assert_eq!(
            catalogue
                .resolve_ref(&crate::content_workspace::EntryRef::id(block_id))
                .unwrap(),
            block_id
        );
        assert_eq!(
            item.entry.fields["splat_world"]["creature"]["id"].as_str(),
            Some(block_id.to_string().as_str())
        );
        assert_eq!(
            std::fs::read_to_string(campaign.path.join("Moved/Rook.md")).unwrap(),
            npc_text
        );

        // The two names and previews belong to the NPCs, even though both
        // entries use the same creature. A rename can reorder the catalogue.
        let file = "Moved/Rook.md";
        std::fs::write(
            campaign.path.join(file),
            guard(npc, "Ashven", "Nightwatch at the east gate."),
        )
        .unwrap();
        let next = index.followed(&BTreeSet::from([file.into()])).unwrap();
        for (snapshot, title, excerpt) in [
            (index, "Rook", "Nightwatch at the west gate."),
            (next, "Ashven", "Nightwatch at the east gate."),
        ] {
            let mut lookup = Lookup {
                index: Some(Arc::new(snapshot)),
                ..Default::default()
            };
            lookup.set_query("nightwatch");
            let rows = lookup
                .result_rows()
                .into_iter()
                .enumerate()
                .map(|(at, row)| (lookup.result_file(at).unwrap().id, (row.title, row.line)))
                .collect::<HashMap<_, _>>();
            assert_eq!(
                rows,
                HashMap::from([
                    (npc, (title.to_owned(), Some(excerpt.to_owned()))),
                    (
                        twin,
                        ("Marl".into(), Some("Nightwatch at the pier.".into()))
                    ),
                ]),
                "each NPC has its own preview in each snapshot"
            );
        }
    }

    #[test]
    fn fmt_f1_world_references_use_file_key_id_then_unique_name() {
        let block = crate::library::note_text("Vault Guard", "creature", None);
        let block =
            splat::content::patch_fields(&block, &[("splat_key", Some("pack:guard".into()))])
                .unwrap();
        let block_id = crate::content_workspace::note_id(&block).unwrap();
        let (_dir, campaign) = campaign_with(&[("Moved/Guard.md", &block)]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        for reference in [
            "[[Moved/Guard|The Guard]]".into(),
            "pack:guard".into(),
            block_id.to_string(),
            "Vault Guard".into(),
        ] {
            let mut npc = crate::world::note_entry("Rook.md", "Rook", String::new());
            npc.fields.insert(
                "splat_world".into(),
                serde_yaml_ng::from_str(&format!("{{type: npc, creature: '{reference}'}}"))
                    .unwrap(),
            );
            assert_eq!(
                index
                    .world_target(&npc, "creature")
                    .map(|at| index.items[at].entry.id),
                Some(block_id),
                "{reference}"
            );
        }
        let mut npc = crate::world::note_entry("Rook.md", "Rook", String::new());
        npc.fields.insert(
            "splat_world".into(),
            serde_yaml_ng::from_str("{type: npc, creature: '[[Tuogh]]'}").unwrap(),
        );
        assert!(index.world_target(&npc, "creature").is_none());
    }

    #[test]
    fn moved_plain_note_changes_ephemeral_id_but_name_links_still_resolve() {
        let npc = Uuid::new_v4();
        let text = entry_note(npc, "Rook", "  type: npc\n  in: '[[Watch House]]'");
        let (_dir, campaign) =
            campaign_with(&[("Rook.md", &text), ("Watch House.md", "# Watch House\n")]);
        let before = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let old_id = before.items[before.place_of(npc).unwrap()].entry.id;
        std::fs::create_dir(campaign.path.join("Moved")).unwrap();
        std::fs::rename(
            campaign.path.join("Watch House.md"),
            campaign.path.join("Moved/Watch House.md"),
        )
        .unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let place = &index.items[index.place_of(npc).unwrap()].entry;
        assert_ne!(place.id, old_id);
        assert_eq!(place.path, "Moved/Watch House.md");
        let from = NoteFile::of(&index.items[index.position(npc).unwrap()].entry);
        assert!(matches!(
            index.resolve_link("Watch House", Some(&from)),
            Go::Item(..)
        ));
        std::fs::write(campaign.path.join("Watch House.md"), "Second place\n").unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert_eq!(index.place_choices(npc).len(), 2);
        // A place that waits for a choice needs fixing, but it is not missing.
        assert_eq!(
            world::broken_links(&index.items[index.position(npc).unwrap()], &index),
            [world::LinkProblem::PlaceMatches(2)]
        );
    }

    #[test]
    fn broken_link_count_ignores_resolved_and_ambiguous_links() {
        let (_dir, campaign) = campaign_with(&[("A/Twin.md", "One\n"), ("B/Twin.md", "Two\n")]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert_eq!(
            index.broken_link_count(
                "[[Gone]] and [[Twin]] and [[A/Twin]]",
                &NoteFile::new(Uuid::nil(), "Note.md")
            ),
            1
        );
        // A Library save reaches the header before the new Lookup snapshot. When a
        // different note acquires the missing name only its linking source needs a scan.
        use crate::library::{LINKS_CHECKED, Loaded, Note, Owner};
        let id = Uuid::new_v4();
        let target = |name: &str| world_file(id, name, "  type: location\n", "A shop.\n");
        let path = "Shop.md";
        std::fs::write(campaign.path.join(path), target("Bakery")).unwrap();
        let before = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        let source = |name: &str| {
            let text = world_file(Uuid::new_v4(), name, "  type: npc\n", "A trader.\n");
            Note::from_entry(
                Entry::parse(&format!("{name}.md"), &text).unwrap(),
                text,
                Owner::Campaign(campaign.clone()),
            )
        };
        let mut library = Loaded::fixture(vec![source("Jane"), source("Sally")]);
        library.refresh_diagnostics();
        assert!(library.broken_link_notes(&before).is_empty());
        library.edit(0, |note| {
            note.entry.as_mut().unwrap().body = "[[MiLl.md#Door]]".into()
        });
        let stale = library
            .issue_rows(Some(&before))
            .links
            .iter()
            .next()
            .unwrap()
            .0;
        let changed = |index: &ContentIndex, words: &str| {
            std::fs::write(campaign.path.join(path), words).unwrap();
            Arc::new(index.followed(&BTreeSet::from([path.to_owned()])).unwrap())
        };
        let body = changed(&before, &format!("{}More words.\n", target("Bakery")));
        LINKS_CHECKED.set(0);
        assert_eq!(library.broken_link_notes(&body), [(0, 1)]);
        assert_eq!(
            LINKS_CHECKED.replace(0),
            0,
            "a body edit keeps the link answers"
        );
        let renamed = changed(&body, &target("Mill"));
        assert!(
            library.broken_link_notes(&renamed).is_empty(),
            "the new name fixed Jane’s link"
        );
        assert_eq!(
            LINKS_CHECKED.replace(0),
            1,
            "only Jane links to the new name"
        );
        assert!(library.issue_note(stale, Some(&renamed)).is_none());
        let back = changed(&renamed, &target("Bakery"));
        assert_eq!(library.broken_link_notes(&back), [(0, 1)]);
        assert_eq!(LINKS_CHECKED.get(), 1, "only Jane lost the link");
    }

    #[test]
    fn campaign_aboleth_copy_has_no_false_broken_links() {
        let source =
            splat::content::definitions::source_file("definitions/creatures/aboleth.md").unwrap();
        let mut entry = splat::content::Entry::parse("Creatures/Watch Aboleth.md", source).unwrap();
        entry.id = Uuid::new_v4();
        entry.key = None;
        let (_dir, campaign) = campaign_with(&[]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let from = NoteFile::of(&entry);
        assert_eq!(index.broken_link_count(&entry.body, &from), 0);
        assert_eq!(
            index.broken_link_count("[[../../srd-5.2.1/pages/258|page 258]]", &from),
            0
        );
        assert_eq!(
            index.broken_link_count(&format!("{}\n[[A truly missing note]]", entry.body), &from),
            1
        );
    }

    #[test]
    fn a_note_a_heading_and_past_play_are_all_found() {
        let keep = world_file(
            Uuid::new_v4(),
            "Keep",
            "  type: location\n  aliases: [Iron Door]",
            "## Iron Door\n\nLocked.\n",
        );
        let (_dir, campaign) = campaign_with(&[
            ("Keep.md", &keep),
            (
                "West Bank.md",
                "---\naliases: [Iron Door]\n---\n# West Bank\n",
            ),
            (
                "Gate Mechanics.md",
                "# Gate Mechanics\n\n## Reliability\n\nA failure range of quartz.\n\n## Gate\n\n## Azu\n",
            ),
            (
                "Western Arch.md",
                "---\naliases: [Gate, Azu]\n---\n# Western Arch\n",
            ),
            (
                "Sessions/Session 1.md",
                "---\nsession_id: x\n---\nThe clerk said quartz.\n",
            ),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let names = |query: &str| -> Vec<String> {
            index
                .search(query)
                .into_iter()
                .map(|at| index.items[at].entry.name.clone())
                .collect()
        };
        assert_eq!(names("gate mechanics")[0], "Gate Mechanics");
        assert_eq!(names("reliability")[0], "Reliability");
        let arch = index.position(world::note_id("Western Arch.md")).unwrap();
        for query in ["gate", "azu"] {
            assert_eq!(names(query)[0], "Western Arch");
            let (best, _) = index.search_best(query, 1);
            assert_eq!(best, [arch], "a heading cannot displace an exact alias");
            let found = index.search(query);
            let heading = found
                .iter()
                .find(|&&at| index.items[at].is_heading())
                .unwrap();
            assert!(
                index.items[*heading].name_match(query).is_none(),
                "a heading is no second file"
            );
        }
        // A body match comes after every name match. A session note has its own results.
        assert_eq!(
            names("quartz"),
            ["Gate Mechanics", "Necklace of Prayer Beads", "Wall of Ice"]
        );
        // The link picker finds a session note by its name.
        assert!(
            index
                .search_best("session 1", 8)
                .0
                .iter()
                .any(|&at| index.items[at].note_role() == Some(Role::Session)),
            "the link picker finds the session note"
        );
        let past = WrittenNotes::default();
        for query in ["g", "i", "r", "w"] {
            let (hits, _) = past.find(&index, query);
            assert!(
                hits.iter().eq(past.ranked_hits(&index, query)),
                "aliases and headings for {query}"
            );
        }
        let (hits, _) = WrittenNotes::default().find(&index, "iron door");
        let hits: Vec<_> = hits.iter().collect();
        assert!(
            matches!(hits.as_slice(), [Hit::Entry(a), Hit::Entry(b), Hit::Heading(c, _), ..]
            if index.items[*a].entry.name == "Keep" && index.items[*b].entry.name == "West Bank" && a == c),
            "both exact aliases precede a typed note's matching heading: {hits:?}"
        );
        let hit = index.search("reliability")[0];
        let (note, heading) = index.target_of(hit);
        assert_eq!(index.items[note].entry.name, "Gate Mechanics");
        assert_eq!(heading.as_deref(), Some("Reliability"));
        assert!(
            !index.names_exactly("reliability"),
            "a heading leaves the note name available"
        );
    }

    #[test]
    fn links_resolve_as_obsidian_does_and_do_not_guess() {
        let (_dir, campaign) = campaign_with(&[
            ("Setting.md", "See [[Verori#Culture]] and [[Twin]].\n"),
            ("Powers/Verori.md", "# Verori\n\n## Culture\n"),
            ("A/Twin.md", "One\n"),
            ("B/Twin.md", "Two\n"),
            ("NPCs/Rook.md", "Upper\n"),
            ("NPCs/rook.md", "Lower\n"),
            ("Lore/Gate.md", "Gate\n"),
            ("Lore/Gate.md.md", "Gate twice\n"),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        // A path names its note exactly; another case only when it names one note.
        let path_of = |path: &str| {
            index
                .at_path(path)
                .map(|at| index.items[at].entry.path.clone())
        };
        assert_eq!(path_of("NPCs/Rook.md").as_deref(), Some("NPCs/Rook.md"));
        assert_eq!(path_of("NPCs/rook").as_deref(), Some("NPCs/rook.md"));
        assert_eq!(path_of("npcs/ROOK.md"), None, "two notes match: neither");
        // `Gate.md` and `Gate.md.md`: each path names its own note; another case takes at most
        // one `.md` off.
        assert_eq!(path_of("Lore/Gate.md").as_deref(), Some("Lore/Gate.md"));
        assert_eq!(path_of("Lore/Gate").as_deref(), Some("Lore/Gate.md"));
        assert_eq!(
            path_of("Lore/Gate.md.md").as_deref(),
            Some("Lore/Gate.md.md"),
            "the exact path names the note"
        );
        assert_eq!(
            path_of("lore/gate.md.md").as_deref(),
            Some("Lore/Gate.md.md"),
            "another case takes one .md off, and names one note"
        );
        assert_eq!(path_of("lore/gate").as_deref(), Some("Lore/Gate.md"));
        assert_eq!(
            path_of("powers/verori.md").as_deref(),
            Some("Powers/Verori.md")
        );
        let at = index.position(world::note_id("Setting.md")).unwrap();
        let from = &index.items[at];
        match index.follow("Verori#Culture", from) {
            Go::Item(position, heading) => {
                assert_eq!(index.items[position].entry.path, "Powers/Verori.md");
                assert_eq!(heading.as_deref(), Some("Culture"));
            }
            _ => panic!("the note exists"),
        }
        assert!(matches!(index.follow("powers/verori", from), Go::Item(..)));
        assert!(matches!(index.follow("Twin", from), Go::Many(found, _) if found.len() == 2));
        assert!(matches!(index.follow("A/Twin", from), Go::Item(..)));
        assert!(
            matches!(index.follow("Ashori Deepcut", from), Go::Missing(name) if name == "Ashori Deepcut")
        );
        assert!(matches!(index.follow("Timeline#^t-1", from), Go::Timeline(id) if id == "t-1"));
        assert!(
            matches!(index.follow("#Anywhere", from), Go::Own(Some(heading)) if heading == "Anywhere")
        );
        // Who links to a note is listed on it.
        let verori = index.position(world::note_id("Powers/Verori.md")).unwrap();
        assert_eq!(index.mentions_of(index.items[verori].entry.id), [at]);
    }

    #[test]
    fn link_choices_belong_to_one_source_and_index() {
        let (_dir, campaign) = campaign_with(&[
            ("A/Twin.md", "## 3\n"),
            ("B/Twin.md", "## 3\n"),
            ("A/Room #3.md", "## 3\n"),
            ("B/Room #3.md", "## 3\n"),
            ("Source.md", "[[Room #3]]\n"),
            ("Other.md", "Another note.\n"),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let source = &index.items[index.at_path("Source.md").unwrap()];
        let other = &index.items[index.at_path("Other.md").unwrap()];
        let reader = &mut world::Reader::default();
        reader.open_item(source);
        let follow = |reader: &mut world::Reader, words| {
            reader.follow_to(&index, &index.note_link(words, None));
            reader.link_choices()[1]
        };
        let second = follow(reader, "Room #3");
        reader.choose_many(&index, second).unwrap();
        assert_eq!(
            reader.requested_passage(),
            None,
            "a literal # is part of the name"
        );
        let second = follow(reader, "Twin#3");
        reader.choose_many(&index, second).unwrap();
        assert_eq!(
            reader.requested_passage().and_then(world::Passage::heading),
            Some("3"),
            "an explicit heading survives the choice"
        );
        follow(reader, "Room #3");
        reader.open_item(other);
        assert!(
            reader.link_choices().is_empty(),
            "changing the source ends its choice"
        );
        let stale = follow(reader, "Room #3");
        std::fs::write(campaign.path.join("AAA.md"), "An earlier note.").unwrap();
        let added = ContentIndex::load(&[], Some(&campaign)).unwrap();
        reader.refresh_choice(&added);
        assert!(
            reader.link_choices().is_empty(),
            "insertion ends a choice before drawing"
        );
        follow(reader, "Room #3");
        std::fs::remove_file(campaign.path.join("B/Room #3.md")).unwrap();
        let changed = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert!(
            reader.choose_many(&changed, stale).is_none(),
            "reload invalidates the old row"
        );
    }

    #[test]
    fn hidden_comments_do_not_supply_search_hits() {
        let (_dir, campaign) = campaign_with(&[(
            "Source.md",
            "The gate.\n\n<!-- vesperbell -->\n%% vesperbell %%\n",
        )]);
        let mut index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        for exposed in [false, true, false] {
            let hits = index.search("vesperbell");
            assert_eq!(
                hits.len(),
                usize::from(exposed),
                "only visible prose matches"
            );
            if exposed {
                assert!(
                    matches!(index.world_excerpt(hits[0], &["vesperbell".to_owned()], ""),
                        Some((_, Some(world::Passage::Excerpt(_, Some(term))))) if term == "vesperbell"),
                    "exposed prose supplies a passage"
                );
            }
            std::fs::write(
                campaign.path.join("Source.md"),
                if exposed {
                    "%% vesperbell %%\n"
                } else {
                    "A vesperbell rang.\n"
                },
            )
            .unwrap();
            index = index
                .followed(&BTreeSet::from(["Source.md".into()]))
                .unwrap();
        }
    }

    #[test]
    fn the_generator_reads_world_notes_and_not_session_notes() {
        let table = |name: &str| {
            format!(
                "<!-- splat:rolls key=npc-name dice=1d2 -->\n\n| d2 | Name |\n|---|---|\n| 1-2 | {name} |\n"
            )
        };
        let session = format!(
            "---\nsession_id: {}\nsession_title: ''\nsession_date: 2026-01-01\nsession_number: 1\n---\n\n{}",
            Uuid::new_v4(),
            table("Session Name")
        );
        let world = table("World Name");
        let (_dir, campaign) = campaign_with(&[
            ("Sessions/Session 1.md", session.as_str()),
            ("NPC Tables.md", world.as_str()),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let tables = index.npc_tables();
        let npc =
            crate::npc_generator::generate(&tables, &mut splat::execution::dice::Random::seeded(1))
                .unwrap();
        assert_eq!(npc.name, "World Name");
        let lookup = || Lookup {
            campaign: Some(campaign.clone()),
            ..Lookup::default()
        };
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
        let mut first = lookup();
        first.held.hold(GeneratedCard {
            campaign: campaign.id,
            place: None,
            npc: npc.clone(),
            sources: tables.sources.clone(),
            problems: tables.problems.clone(),
        });
        first.recover(&mut drafts);
        drafts.restart();
        let mut second = lookup();
        second.recover(&mut drafts);
        assert_eq!(second.generated(), Some(&npc));
        assert_eq!(second.generator_facts().0, tables.sources.as_slice());

        // The table moved outside the app. Undo restores the original card's source.
        std::fs::rename(
            campaign.path.join("NPC Tables.md"),
            campaign.path.join("New Tables.md"),
        )
        .unwrap();
        second.index = Some(Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap()));
        second.show_card();
        use crate::npc_generator::{Part, Reroll};
        for action in [Reroll::Part(Part::Name), Reroll::All] {
            second.reroll_generated(action);
            assert_eq!(second.generator_facts().0, ["npc-name: New Tables.md"]);
            second.undo_reroll_generated();
            assert_eq!(second.generated(), Some(&npc));
            assert_eq!(second.generator_facts().0, tables.sources.as_slice());
        }
        second.discard_generated();
        second.recover(&mut drafts);
        assert!(drafts.is_empty());

        // Review of PR 355: a link's words and the note it opens agree. A session's name
        // (`Session 1: The Crossing`) shows only on a link that opens that session: by its path,
        // or by its bare stem when no other note has that stem.
        let crossing = format!(
            "---\nsession_id: {}\nsession_title: The Crossing\nsession_date: 2026-01-01\nsession_number: 1\n---\n\nWe crossed.\n",
            Uuid::new_v4()
        );
        let links = "[[Sessions/Session 1]] · [[Notes/Session 1]] · [[Session 1]]\n";
        let words = |index: &ContentIndex| -> Vec<(String, String)> {
            let at = index.position(world::note_id("Links.md")).unwrap();
            let item = &index.items[at];
            world::each_link(links)
                .into_iter()
                .map(|(_, _, target, _)| {
                    let opens = match index.follow(&target, item) {
                        Go::Item(position, _) => index.items[position].entry.path.clone(),
                        _ => String::new(),
                    };
                    let shown = world::link_words(&target, index.session_names());
                    (shown, opens)
                })
                .collect()
        };
        let pair = |shown: &str, opens: &str| (shown.to_owned(), opens.to_owned());
        let (_dir, both) = campaign_with(&[
            ("Sessions/Session 1.md", crossing.as_str()),
            ("Notes/Session 1.md", "A note, not a session.\n"),
            ("Links.md", links),
        ]);
        let index = ContentIndex::load(&[], Some(&both)).unwrap();
        let shown = words(&index);
        assert_eq!(
            shown[..2],
            [
                pair("Session 1: The Crossing", "Sessions/Session 1.md"),
                pair("Notes/Session 1", "Notes/Session 1.md"),
            ]
        );
        // Two notes have the stem: the bare link keeps its own words.
        assert_eq!(shown[2].0, "Session 1");
        // The reader's markdown says the same.
        let body = &index.items[index.position(world::note_id("Links.md")).unwrap()]
            .entry
            .body;
        assert!(body.contains("[Session 1: The Crossing]("), "{body}");
        assert!(body.contains("[Notes/Session 1]("), "{body}");
        let (_dir, one) = campaign_with(&[
            ("Sessions/Session 1.md", crossing.as_str()),
            ("Links.md", links),
        ]);
        let index = ContentIndex::load(&[], Some(&one)).unwrap();
        assert_eq!(
            words(&index)[2],
            pair("Session 1: The Crossing", "Sessions/Session 1.md")
        );
    }

    #[test]
    fn world_entries_form_a_tree_and_name_themselves_in_mentions() {
        let city = Uuid::new_v4();
        let city_note = entry_note(
            city,
            "Ixdoash",
            "  type: location\n  aliases: [Port, Old Port, Dock, Pit]",
        );
        let pit = entry_note(
            Uuid::new_v4(),
            "The Pit",
            &format!("  type: location\n  in: {{id: {city}}}\n  aliases: [Dock]"),
        );
        let gravel = world_file(
            Uuid::new_v4(),
            "Gravel",
            "  type: npc\n  aliases: [Champion]\n  status: alive\n  in: '[[The Pit]]'",
            "He keeps the reliquary.",
        );
        let (_dir, campaign) = campaign_with(&[
            ("Locations/Ixdoash.md", city_note.as_str()),
            ("Locations/The Pit.md", pit.as_str()),
            ("NPCs/Gravel.md", gravel.as_str()),
            (
                "Sessions/Session 1.md",
                "---\nsession_id: x\n---\nThe champion waved.\n",
            ),
            ("Rumours.md", "Talk in the tavern.\n"),
            ("Notes/Old.md", "Old talk.\n"),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert!(index.errors.is_empty(), "{:?}", index.errors);
        let groups = index.world_groups("");
        // Row 35: a note in the campaign folder itself is in the root group (the empty path),
        // never in a folder called `Notes`; a real `Notes` folder is a group of its own.
        let names = |key: &str| -> Vec<&str> {
            groups[&(3, key.to_owned())]
                .iter()
                .map(|&(at, _)| index.items[at].entry.name.as_str())
                .collect()
        };
        assert_eq!(names(""), ["Rumours"]);
        assert_eq!(names("Notes"), ["Old"]);
        let locations = &groups[&(1, "Locations".to_owned())];
        let rows: Vec<_> = locations
            .iter()
            .map(|&(at, depth)| (index.items[at].entry.name.as_str(), depth))
            .collect();
        assert_eq!(rows, [("Ixdoash", 0), ("The Pit", 1)]);
        let at = index.position(city).unwrap();
        let inside = index.inside(&index.items[at].entry);
        assert_eq!(index.items[inside[0]].entry.name, "The Pit");
        let gravel = groups[&(0, "NPCs".to_owned())][0].0;
        let mentions = index.mentions_of(index.items[gravel].entry.id);
        assert_eq!(index.items[mentions[0]].entry.name, "Session 1");
        assert_eq!(index.place_suggestions("").count(), 2);
        assert_eq!(index.place_named("old port").unwrap().id, city);
        assert!(index.place_named("locations/ixdoash").is_none(), "a path");
        assert!(index.place_named("dock").is_none(), "two locations");
        let dock = index.search("type:location dock");
        assert_eq!(dock.len(), 2);
        assert!(
            !index.unique_first(&dock, "dock"),
            "a shared alias needs a choice"
        );
        assert_eq!(index.items[at].matched_alias("pit"), Some("Pit"));
        assert!(
            index.names_exactly("old port"),
            "an alias is an existing name"
        );
        assert_eq!(
            index.search_best("pit", 1).0,
            [at],
            "rank aliases before the link limit"
        );
        assert_eq!(
            index.search("type:location pit"),
            [at, inside[0]],
            "an exact alias beats a word in another title"
        );
        assert!(index.place_named("champion").is_none(), "an NPC");
        assert_eq!(index.place_suggestions("por").collect::<Vec<_>>(), ["Port"]);
        // Search narrows the page, and a whole note's words count.
        assert_eq!(index.world_groups("champion").len(), 1);

        let op = filters::Op::In;
        let found = index.filter_options(op).find("old port", &[]);
        let rows = op.rows(&index, &found, 0..found.len(), "old port");
        assert_eq!(
            rows.iter()
                .map(|row| (
                    row.label.as_str(),
                    row.value.as_str(),
                    row.detail.as_deref()
                ))
                .collect::<Vec<_>>(),
            [("Old Port → Ixdoash", "Ixdoash", None)],
            "an alias offers its owner and inserts the canonical name without a redundant path"
        );
        let mixed = "in:\"Old Port\" TYPE:Npc RELIQUARY";
        assert!(
            index.search(mixed) == [gravel]
                && index.world_groups(mixed)[&(0, "NPCs".into())] == [(gravel, 0)],
            "Lookup and World apply the same nested Place, alias, type and words"
        );
        assert!(
            index.search("in:Ixdoash type:npc missing").is_empty()
                && index.search("in:Ixdoash type:npc type:location").is_empty(),
            "every predicate must match, including repeated types and the free text"
        );
        assert!(
            index.search("mentions:Champion").is_empty(),
            "the session is outside World"
        );

        // A plain note gains a mention by alias and a link to another plain note.
        let path = "Notes/Old.md";
        std::fs::write(
            campaign.path.join(path),
            "The champion spoke.\n\n[[Rumours]]\n",
        )
        .unwrap();
        let edited = index
            .followed(&[path.to_owned()].into_iter().collect())
            .unwrap();
        let old = edited.position(world::note_id(path)).unwrap();
        assert!(
            edited.search("mentions:Gravel mentions:Rumours") == [old]
                && edited.search("mentions:Gravel in:Ixdoash").is_empty(),
            "the edited plain note mentions both targets without acquiring a Place"
        );

        let mut lookup = Lookup {
            campaign: Some(campaign),
            index: Some(Arc::new(edited)),
            ..Default::default()
        };
        lookup.set_query("Pit");
        assert_eq!(
            lookup.current,
            Some(at),
            "the literal alias opens its owner"
        );
        assert_eq!(
            lookup.result_row(0).unwrap().line.as_deref(),
            Some("Alias · Pit")
        );
        assert_eq!(
            lookup.new_name(),
            None,
            "no duplicate creation from an alias"
        );
        lookup.set_query("type:location Dock");
        assert_eq!((lookup.current, lookup.highlighted()), (None, None));
        lookup.close_results();
        assert!(
            lookup.results_shown(),
            "Enter waits for a choice between aliases"
        );
        assert_eq!(lookup.result_count(), 2);
        for row in lookup.result_rows() {
            assert!(row.detail.contains(&format!("Locations/{}.md", row.title)));
            assert_eq!(row.line.as_deref(), Some("Alias · Dock"));
        }
        assert!(lookup.results().open(&mut lookup, 1));
        assert_eq!(lookup.highlighted(), Some(1));
        lookup.set_query(mixed);
        assert!(
            lookup.current == Some(gravel) && lookup.result_row(0).unwrap().terms == ["reliquary"],
            "Lookup opens the match and marks only the free words"
        );
        for query in [
            "in:Dock",
            "in:\"Old Port",
            "type:",
            "mentions:Gravel absent",
        ] {
            lookup.set_query(query);
            assert_eq!(
                (lookup.match_count(), lookup.new_name()),
                (0, None),
                "{query} offers no result and no new title"
            );
        }
    }

    fn flat_note(name: &str, fields: &str, body: &str) -> String {
        format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: {name}\n{fields}\n---\n\n# {name}\n\n{body}",
            Uuid::new_v4()
        )
    }

    #[test]
    fn a_fact_has_one_home_and_shows_on_every_page_it_concerns() {
        let zarel = flat_note(
            "Zarel",
            "splat_type: npc\nsplat_in: '[[The Arena]]'\nsplat_part_of:\n- '[[Arena Guild]]'\n- '[[Nobody]]'",
            "Tiefling. The Games-Master.\n\n- **Look:** Gilded [[Horn Rings|horn rings]], loud and new.\n- **Says:** \"Filed!\"\n\nSee [[Horn Rings]].\n",
        );
        let rings = flat_note("Horn Rings", "splat_type: lore", "Rings on horns.\n");
        let guild = flat_note(
            "Arena Guild",
            "splat_type: faction\nsplat_leader: '[[Zarel]]'",
            "The organizers.\n",
        );
        let arena = flat_note(
            "The Arena",
            "splat_type: location\nsplat_controlled_by: '[[Arena Guild]]'",
            "- A list first.\n",
        );
        let massacre = flat_note(
            "The Massacre",
            "splat_type: event\nsplat_when: about 120 years ago\nsplat_participants: ['[[Rook]]', '[[Rook|The guard]]']",
            "Soldiers fired at [[The Arena]].\n",
        );
        let revolt = flat_note(
            "The Revolt",
            "splat_type: war\nsplat_when: 90 years ago\nsplat_until: 85 years ago",
            "The Arena fell.\n",
        );
        let undated = flat_note("The Feast", "splat_type: event", "At the Arena.\n");
        // The DM wrote these types by hand, in other cases: they are the types above.
        let rook = flat_note(
            "Rook",
            "splat_type: NPC\nsplat_occupation: Lamplighter\ntags: [westgate, Zarel]\nsplat_relationships: ['Mentor of [[Watches/Night Watch|Watch]]']",
            "Keeps the gate.\n",
        );
        let watch = flat_note("Night Watch", "splat_type: City Guard", "Lamps.\n");
        let bells = flat_note("Bell Watch", "splat_type: city  guard", "Bells.\n");
        let (_dir, campaign) = campaign_with(&[
            ("NPCs/Zarel.md", zarel.as_str()),
            ("NPCs/Rook.md", rook.as_str()),
            ("Watches/Night Watch.md", watch.as_str()),
            ("Watches/Bell Watch.md", bells.as_str()),
            ("Lore/Horn Rings.md", rings.as_str()),
            ("Factions/Arena Guild.md", guild.as_str()),
            ("Places/The Arena.md", arena.as_str()),
            ("History/The Revolt.md", revolt.as_str()),
            ("History/The Massacre.md", massacre.as_str()),
            ("History/The Feast.md", undated.as_str()),
            ("Setting.md", "```\n[[Horn Rings]]\n```\n"),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert!(index.errors.is_empty(), "{:?}", index.errors);
        let named = |name: &str| {
            index
                .items
                .iter()
                .position(|item| item.entry.name == name)
                .unwrap()
        };
        let id = |name: &str| index.items[named(name)].entry.id;
        let names = |positions: &[usize]| -> Vec<String> {
            positions
                .iter()
                .map(|&at| index.items[at].entry.name.clone())
                .collect()
        };

        // Lines: the fact, then the line of links. Code holds no line, only the page.
        let about = index.lines_about(id("Horn Rings"));
        let lines: Vec<_> = about
            .iter()
            .map(|mention| {
                let from = &index.items[mention.source];
                (
                    from.entry.name.as_str(),
                    mention
                        .line
                        .map(|line| (from.lines[line].words(), from.lines[line].bare)),
                )
            })
            .collect();
        assert_eq!(
            lines,
            [
                ("Setting", None),
                (
                    "Zarel",
                    Some(("Look: Gilded horn rings, loud and new.".to_owned(), false))
                ),
                ("Zarel", Some(("See Horn Rings.".to_owned(), true))),
            ]
        );
        assert_eq!(
            names(&index.mentions_of(id("Horn Rings"))),
            ["Setting", "Zarel"]
        );
        assert_eq!(
            names(&index.search("mentions:\"Horn Rings\"")),
            ["Setting", "Zarel"],
            "the filter lists each source from World lines once"
        );
        assert_eq!(
            names(&index.search("type:\"CITY guard\"")),
            ["Bell Watch", "Night Watch"],
            "type matches both spellings of this custom type"
        );
        assert_eq!(
            names(&index.search("in:\"The Arena\" mentions:\"Horn Rings\" type:npc")),
            ["Zarel"],
            "all three filters can select a single note without a text query"
        );

        // Summary: the first paragraph, in Lookup rows and under a link.
        let item = &index.items[named("Zarel")];
        assert_eq!(item.summary(), "Tiefling. The Games-Master.");
        assert!(
            item.result_detail()
                .ends_with("· Tiefling. The Games-Master.")
        );
        assert_eq!(index.items[named("The Arena")].summary(), "");

        // Relations: written on the smaller subject, shown from both ends.
        assert_eq!(names(index.members(id("Arena Guild"))), ["Zarel"]);
        let arena = &index.items[named("The Arena")].entry;
        assert!(names(&index.inside(arena)).contains(&"Zarel".to_owned()));
        let groups = index.groups_of(&item.entry);
        assert_eq!(
            groups[0],
            ("Arena Guild".to_owned(), Some(named("Arena Guild")))
        );
        assert_eq!(groups[1], ("Nobody".to_owned(), None));

        // One link per note, with a direction even for a label the DM wrote.
        let connections = |name: &str| {
            world::related::related_facts(&index.items[named(name)], &index)
                .relationships
                .into_iter()
                .map(|page| (page.name, page.detail))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            connections("Zarel"),
            [("Arena Guild".into(), "Leads".into())]
        );
        assert_eq!(
            connections("Arena Guild"),
            [("The Arena".into(), "Controls".into())]
        );
        let role = "Rook · Mentor of Night Watch";
        assert_eq!(connections("Night Watch"), [("Rook".into(), role.into())]);
        assert_eq!(
            connections("Rook"),
            [
                ("Night Watch".into(), role.into()),
                ("The Massacre".into(), "Participated in".into()),
            ]
        );
        assert!(!index.world_checks().alone.contains(&named("Night Watch")));
        assert_eq!(names(index.history_of(id("Rook"))), ["The Massacre"]);
        for word in ["lamplighter", "westgate", "mentor"] {
            assert!(index.search(word).contains(&named("Rook")), "{word}");
            assert!(
                index.world_groups(word)[&(0, "NPCs".into())].contains(&(named("Rook"), 0)),
                "{word}"
            );
        }
        assert_eq!(
            index
                .match_line(named("Rook"), &["lamplighter".into()])
                .as_deref(),
            Some("Occupation · Lamplighter")
        );
        assert!(
            !index.mentions_of(id("Zarel")).contains(&named("Rook")),
            "a tag is not a mention"
        );

        // Events: any dated entry, oldest first, on each page it concerns.
        assert_eq!(
            names(index.history_of(id("The Arena"))),
            ["The Massacre", "The Revolt"]
        );
        let groups = index.world_groups("");
        let history: Vec<usize> = groups[&(2, HISTORY.to_owned())]
            .iter()
            .map(|&(at, _)| at)
            .collect();
        assert_eq!(names(&history), ["The Massacre", "The Revolt"]);
        assert!(groups.contains_key(&(2, "Lore".to_owned())));
        assert!(groups.contains_key(&(2, "Events".to_owned())));
        // `NPC` and `npc` are one type: one group, and both NPCs can join a fight. A type
        // written with two spaces is the type with one.
        let npcs: Vec<usize> = groups[&(0, "NPCs".to_owned())]
            .iter()
            .map(|&(at, _)| at)
            .collect();
        assert_eq!(names(&npcs), ["Rook", "Zarel"], "{groups:?}");
        for npc in ["Rook", "Zarel"] {
            let entry = &index.items[named(npc)].entry;
            assert!(world::fights(entry), "{npc} can join a fight");
            assert_eq!(world::type_label(&world::world_type(entry)), "NPC");
        }
        let watches: Vec<usize> = groups[&(2, "City guards".to_owned())]
            .iter()
            .map(|&(at, _)| at)
            .collect();
        assert_eq!(
            names(&watches),
            ["Bell Watch", "Night Watch"],
            "one group for one type: {groups:?}"
        );

        // Folders belong to the DM: a new entry goes where its type already is.
        assert_eq!(
            index.type_folder(&world::WorldType::LOCATION).as_deref(),
            Some("Places")
        );
        assert_eq!(
            index.type_folder(&world::WorldType::from_words("quest")),
            None
        );
        world::create_entry(&campaign, "Watch House", &crate::world::WorldType::LOCATION).unwrap();
        assert!(campaign.path.join("Places/Watch House.md").exists());
        world::create_entry(
            &campaign,
            "Find the Key",
            &crate::world::WorldType::from_words("quest"),
        )
        .unwrap();
        assert!(campaign.path.join("Quests/Find the Key.md").exists());
    }

    #[test]
    fn a_place_inside_itself_is_reported_and_still_listed() {
        let note = |id: Uuid, name: &str, parent: Uuid| {
            entry_note(
                id,
                name,
                &format!("  type: location\n  in: {{id: {parent}}}"),
            )
        };
        // A and B are each in the other; a chain of rooms leads into the loop, each in the one
        // before. Each note is walked once, whatever the chain's length (#1100). As many notes
        // name a place that no note has: each name is looked for among its own items only.
        let mut walked = Vec::new();
        let mut visited = Vec::new();
        for rooms in [10, 200] {
            let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
            let ids: Vec<Uuid> = (0..rooms).map(|_| Uuid::new_v4()).collect();
            let mut notes = vec![
                ("Locations/A.md".to_owned(), note(a, "A", b)),
                ("Locations/B.md".to_owned(), note(b, "B", a)),
            ];
            for (at, id) in ids.iter().enumerate() {
                let parent = if at == 0 { a } else { ids[at - 1] };
                notes.push((
                    format!("Locations/Room {at}.md"),
                    note(*id, &format!("Room {at}"), parent),
                ));
                notes.push((
                    format!("Locations/Lost {at}.md"),
                    entry_note(
                        Uuid::new_v4(),
                        &format!("Lost {at}"),
                        &format!("  type: location\n  in: '[[Nowhere {at}]]'"),
                    ),
                ));
            }
            let notes: Vec<(&str, &str)> = notes
                .iter()
                .map(|(path, text)| (path.as_str(), text.as_str()))
                .collect();
            let (_dir, campaign) = campaign_with(&notes);
            let before = PLACES_WALKED.with(std::cell::Cell::get);
            let looked = TARGETS_VISITED_BY_NAME.with(std::cell::Cell::get);
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            walked.push(PLACES_WALKED.with(std::cell::Cell::get) - before);
            visited.push(TARGETS_VISITED_BY_NAME.with(std::cell::Cell::get) - looked);
            // The reader makes the loop's warning once for the note and the index, however
            // many frames draw it.
            let made = LOOP_WORDS_MADE.with(std::cell::Cell::get);
            let mut reader = crate::world::Reader::default();
            let item = &index.items[index.position(a).unwrap()];
            for _ in 0..3 {
                let facts = reader.body_facts(item, &index, Some(&campaign));
                assert!(
                    facts
                        .warnings
                        .iter()
                        .any(|words| words.starts_with("A is in B")),
                    "the reader shows the loop: {:?}",
                    facts.warnings
                );
            }
            assert_eq!(
                LOOP_WORDS_MADE.with(std::cell::Cell::get) - made,
                1,
                "the warning is made once, not in each frame"
            );
            assert!(index.errors.is_empty(), "{:?}", index.errors);
            assert_eq!(
                index.place_loop_words(a).as_deref(),
                Some("A is in B, and B is in A. Change one of them."),
                "each note's warning starts at the note"
            );
            assert_eq!(
                index.place_loop_words(b).as_deref(),
                Some("B is in A, and A is in B. Change one of them.")
            );
            assert!(
                ids.iter().all(|&id| !index.in_place_loop(id)),
                "a room that leads into the loop is not in it"
            );
            assert_eq!(
                index.world_groups("")[&(1, "Locations".to_owned())].len(),
                2 * rooms + 2,
                "the loop, the rooms and the notes with a missing place are all listed"
            );
        }
        // Each note is stepped on once, and a walk that meets one again steps once more.
        assert!(
            walked
                .iter()
                .zip([10, 200])
                .all(|(&walked, rooms)| walked <= 2 * (2 * rooms + 2)),
            "the place check walks each note a bounded number of times: {walked:?}"
        );
        assert!(
            visited
                .iter()
                .zip([10, 200])
                .all(|(&visited, rooms)| visited <= 2 * rooms),
            "a name no note has is looked for among its own items, not among all: {visited:?}"
        );
    }

    #[test]
    fn a_new_name_keeps_the_dms_letters() {
        // iter-21-T-FT1: only the first letter becomes a capital, and only with no capital typed.
        for (typed, name) in [
            ("toll at the old mill", "Toll at the old mill"),
            ("  toll   at the  old mill ", "Toll at the old mill"),
            ("McTavish", "McTavish"),
            ("old McTavish", "old McTavish"),
            ("d’Arcy", "d’Arcy"),
            ("d’arcy", "D’arcy"),
            ("éowyn of rohan", "Éowyn of rohan"),
            ("3 crows inn", "3 crows inn"),
            ("   ", ""),
        ] {
            assert_eq!(typed_name(typed), name, "typed {typed:?}");
        }
        // Round 29 FK9: a typed word that is an entry's name without its kind tag names that
        // entry, so it is no new name.
        for (name, typed, names) in [
            ("Frightened [Condition]", "frightened", true),
            ("Frightened [Condition]", "frightened [condition]", true),
            ("Guard", "guard", true),
            ("Élan", "élan", true),
            ("Élan [Condition]", "élan", true),
            ("Frightened [Condition]", "fright", false),
            ("[Condition]", "condition", false),
            // Words in brackets that are no kind tag are part of the name.
            ("Mara [North]", "mara", false),
            ("Mara [North]", "mara [north]", true),
            ("Prone [Condition]", "prone", true),
            ("Cloud [Area of Effect]", "cloud", true),
        ] {
            assert_eq!(
                exact_names(name).iter().any(|exact| exact == typed),
                names,
                "{name:?} for {typed:?}"
            );
        }
        // The file name, the saved name and the heading are the name the action shows.
        let (_dir, campaign) = campaign_with(&[]);
        let name = typed_name("toll at the old mill");
        let id = world::create_entry(&campaign, &name, &crate::world::WorldType::NPC).unwrap();
        let text = std::fs::read_to_string(campaign.path.join("NPCs/Toll at the old mill.md"))
            .expect("the file is named as the action said");
        let (entries, _) = splat::content::read_directory(&campaign.path).unwrap();
        let entry = entries.iter().find(|entry| entry.id == id).unwrap();
        assert_eq!(entry.name, "Toll at the old mill");
        assert!(
            text.contains("\nsplat_name: Toll at the old mill\n"),
            "{text}"
        );
        assert!(text.contains("\n# Toll at the old mill\n"), "{text}");
    }

    #[test]
    fn names_match_whole_words_only() {
        assert!(names_word(
            "The cultist casts Ashfall, using Wisdom",
            "Ashfall"
        ));
        assert!(!names_word("The Ashfallen", "Ashfall"));
        assert!(names_word("casts fire bolt.", "Fire Bolt"));
        assert!(!names_word("anything", ""));
    }

    #[test]
    fn search_ranks_exact_then_prefix_then_word_and_covers_built_in_content() {
        let index = ContentIndex::load(&[], None).unwrap();
        let octopus = index
            .items
            .iter()
            .position(|item| item.entry.name == "Giant Octopus")
            .unwrap();
        let library = crate::library::load(None).unwrap();
        let at = library
            .notes
            .iter()
            .position(|note| note.name() == "Giant Octopus")
            .unwrap();
        for (q, typo) in [("grapple", false), ("ink cloud", false), ("grppled", true)] {
            assert!(
                index.search_typos(q).contains(&(octopus, typo)),
                "Lookup {q}"
            );
            let found = library.index().find(
                &library,
                (crate::library::Scope::All, presentation::Section::All, None),
                q,
                &Default::default(),
            );
            let row = found.row_of(at).expect("Library finds the action");
            assert_eq!(row >= found.typo_from(), typo, "Library {q}");
        }
        assert!(
            index
                .match_line(octopus, &["grapple".into()])
                .unwrap()
                .to_lowercase()
                .contains("grapple")
        );
        assert!(
            !index
                .search_best("grapple", usize::MAX)
                .0
                .contains(&octopus)
        );
        let arrow = index.search("powdered rhubarb leaf")[0];
        assert_eq!(index.items[arrow].entry.name, "Acid Arrow");
        assert!(
            index
                .match_line(arrow, &["rhubarb".into()])
                .unwrap()
                .contains("powdered rhubarb leaf")
        );
        assert!(index.match_line(arrow, &["description".into()]).is_none());
        let mut spells = 0;
        for (at, item) in index.items.iter().enumerate() {
            let Some(spell) = item.entry.spell() else {
                continue;
            };
            let Some(card::Card::Object(card)) = index.card(&index.result_destination(at)) else {
                panic!("missing card for {}", item.entry.name);
            };
            let display = card.spell.as_ref().expect("a spell has a description");
            let words = &*display.description;
            assert!(
                !words.is_empty() && !card.line.is_empty(),
                "{}",
                item.entry.name
            );
            assert_eq!(words, presentation::spell_markdown(spell.description, true));
            assert!(
                card.facts().iter().any(|(name, _)| name == "Range"),
                "{}",
                item.entry.name
            );
            assert!(!words.contains("Original layout:") && !words.contains("<!-- splat:"));
            if item.entry.name == "Prestidigitation" {
                assert!(card.line.starts_with("You create a magical effect"));
                assert!(card.facts().contains(&("Components".into(), "V, S".into())));
                for effect in [
                    "Sensory Effect",
                    "Fire Play",
                    "Clean or Soil",
                    "Minor Sensation",
                    "Magic Mark",
                    "Minor Creation",
                ] {
                    assert!(words.contains(effect), "{effect}");
                }
                assert!(words.ends_with("has no monetary worth."));
            }
            spells += 1;
        }
        assert_eq!(spells, 339);
        let results = index.search("fireball");
        assert_eq!(index.items[results[0]].entry.name, "Fireball");
        let fireball = index.match_line(results[0], &["fireball".into()]);
        let goblin = index.match_line(index.search("goblin warrior")[0], &["goblin".into()]);
        assert!(
            fireball.is_none()
                && goblin
                    .as_deref()
                    .is_some_and(|line| line.contains("goblin takes")),
            "show the creature’s action and leave a title-only match quiet: {fireball:?}, {goblin:?}"
        );
        let wolves = index.search("wolf");
        assert_eq!(index.items[wolves[0]].entry.name, "Wolf");
        assert!(wolves.len() > 1);
        // M3, mixed kinds: a creature ranks in the one creature order (a word and a name that
        // only holds the search are one tier), every other kind keeps its word tiers, and
        // results of one tier sort by origin (the campaign's first) and then by name.
        let creature = |name: &str| {
            splat::content::formats::fixture(
                "Fixture.md",
                &format!(
                    "splat_id: {}\nsplat_kind: creature\nsplat_name: {name}\nsplat_creature: {{}}\n",
                    Uuid::new_v4()
                ),
                "",
            )
            .expect("schema-2 fixture")
        };
        let (_dir, campaign) = campaign_with(&[
            ("Creatures/Ashwolf.md", &creature("Ashwolf")),
            ("Bad Wolf.md", "# Bad Wolf\n\nA story.\n"),
            ("Werewolf Lore.md", "# Werewolf Lore\n\nSilver.\n"),
        ]);
        // A package that the campaign does not use, for `unused_creatures`: five names that hold
        // `fenstalker` sort before the exact name.
        let (fens, modules) = fen_book();
        for name in [
            "Ancient Fenstalker",
            "Bog Fenstalker",
            "Cave Fenstalker",
            "Dread Fenstalker",
            "Elder Fenstalker",
            "Fenstalker",
        ] {
            std::fs::write(
                fens.path().join(format!("Creatures/{name}.md")),
                creature(name),
            )
            .unwrap();
        }
        let index = ContentIndex::load(&modules, Some(&campaign)).unwrap();
        let kinds: Vec<(&str, &str)> = index
            .search("wolf")
            .into_iter()
            .map(|at| &index.items[at].entry)
            .map(|entry| (entry.name.as_str(), entry.kind.as_str()))
            .filter(|(name, _)| {
                [
                    "Wolf",
                    "Ashwolf",
                    "Bad Wolf",
                    "Dire Wolf",
                    "Werewolf",
                    "Winter Wolf",
                    "Werewolf Lore",
                ]
                .contains(name)
            })
            .collect();
        let names: Vec<&str> = kinds.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            [
                // The exact name.
                "Wolf",
                // One tier: the campaign's creature that holds the search inside a word, and its
                // note that holds it as a word, by name; then the book's creatures, by name.
                "Ashwolf",
                "Bad Wolf",
                "Dire Wolf",
                "Werewolf",
                "Winter Wolf",
                // A note's name that holds the search inside a word keeps its later tier.
                "Werewolf Lore",
            ],
            "{kinds:?}"
        );
        assert_ne!(
            kinds[1].1, kinds[2].1,
            "the tie is between two kinds: {kinds:?}"
        );
        // F1 (review of PR 450): the encounter search's `Use it` offers an unused package's
        // creatures in the same order, ranked before it takes five, so the exact name is first
        // also after five names that hold it. The campaign's own Ashwolf is in use, never offered.
        let unused = |query: &str| -> Vec<String> {
            index
                .unused_creatures(query)
                .into_iter()
                .map(|(_, _, name, _)| name)
                .collect()
        };
        assert_eq!(
            unused("fenstalker"),
            [
                "Fenstalker",
                "Ancient Fenstalker",
                "Bog Fenstalker",
                "Cave Fenstalker",
                "Dread Fenstalker",
            ]
        );
        assert_eq!(
            unused("wolf"),
            [
                "Wolf",
                "Dire Wolf",
                "Giant Wolf Spider",
                "Werewolf",
                "Winter Wolf"
            ]
        );
        // P2 of the review of PR 450: the encounter search keeps its five for its view. A
        // repaint with the same words and the same index visits no name; new words rank again,
        // as typed only (no typo compared); another load of the index ranks again.
        let names = || UNUSED_NAMES.get();
        let typos = crate::matching::typo_checks;
        let ctx = StateContext::new();
        let view = "search";
        let kept = |index: &ContentIndex, query: &str| {
            index
                .unused_creatures_kept(&ctx, view, query)
                .iter()
                .map(|(_, _, name, _)| name.clone())
                .collect::<Vec<_>>()
        };
        assert!(kept(&index, "fenstalker").contains(&"Fenstalker".to_owned()));
        let (visited, compared) = (names(), typos());
        for _ in 0..5 {
            kept(&index, "fenstalker");
        }
        assert_eq!(names(), visited, "an unchanged repaint visits no name");
        let wolves = kept(&index, "wolf");
        assert!(names() > visited, "new words rank again");
        assert_eq!(typos(), compared, "as typed only: no typo is compared");
        assert!(wolves.contains(&"Winter Wolf".to_owned()));
        let visited = names();
        let index = ContentIndex::load(&modules, Some(&campaign)).unwrap();
        kept(&index, "wolf");
        assert!(names() > visited, "another load of the index ranks again");
    }
    #[test]
    fn words_find_a_name_in_any_order_and_with_a_typo() {
        let index = ContentIndex::load(&[], None).unwrap();
        let first = |query: &str| index.items[index.search(query)[0]].entry.name.clone();
        let potion = first("potion of healing");
        assert!(potion.starts_with("Potion of Healing"), "{potion}");
        for query in ["healing potion", "potion healing", "potoin of healng"] {
            assert_eq!(first(query), potion, "{query}");
        }
        assert!(
            index
                .search("healing")
                .into_iter()
                .any(|at| index.items[at].entry.name == potion)
        );
        // A typo comes after every name that has the word as typed.
        let fire = index.search("fire");
        let typo = fire
            .iter()
            .position(|&at| !index.items[at].lower.contains("fire"))
            .unwrap_or(fire.len());
        assert!(
            fire[typo..]
                .iter()
                .all(|&at| !index.items[at].lower.contains("fire"))
        );
    }

    #[test]
    fn what_the_dm_wrote_ranks_as_typed_before_a_typo() {
        let written = |title: &str, text: &str| Written {
            title: title.into(),
            detail: String::new(),
            text: text.into(),
            place: WrittenIn::Event(String::new()),
        };
        let mut lookup = Lookup {
            index: Some(Arc::new(index_of(vec![note_item(
                "Road",
                "Lanterns burn here.",
            )]))),
            ..Default::default()
        };
        lookup.set_written(vec![written("Lanterns", "[[hidden-token|Harbour Watch]]")]);
        lookup.set_query("lanterns");
        assert_eq!(
            lookup.showing(),
            Showing::Written(0),
            "the exact event title wins"
        );
        lookup.set_query("hidden-token");
        assert_eq!(lookup.match_count(), 0);
        lookup.set_query("harbour");
        assert_eq!(lookup.match_count(), 1);
        let earlier = lookup.written.clone();
        assert!(lookup.replace_written(vec![written("Beacon", "West gate")]));
        lookup.refresh_matches();
        assert_eq!(lookup.match_count(), 0, "the replaced words left the index");
        lookup.set_query("beacon");
        assert_eq!(lookup.match_count(), 1);
        lookup.set_query("west gate");
        let mut previous = Lookup {
            index: lookup.index(),
            written: earlier,
            ..Default::default()
        };
        previous.set_query("harbour");
        for (panel, title, line) in [
            (&previous, "Lanterns", "Harbour Watch"),
            (&lookup, "Beacon", "West gate"),
        ] {
            let row = panel.result_row(0).unwrap();
            assert_eq!(
                (row.title.as_str(), row.line.as_deref()),
                (title, Some(line)),
                "a written hit and preview share one revision"
            );
        }
        let before = lookup.results();
        lookup.replace_written(vec![written("Beacon", "West gate")]);
        assert!(
            before.open(&mut lookup, 0),
            "unchanged words keep their result"
        );
        let open = lookup.reader_target().unwrap();
        let mut session = written("Beacon", "Another watch");
        session.place = WrittenIn::Session(Uuid::from_u128(9));
        lookup.set_written(vec![session, written("Beacon", "West gate")]);
        lookup.press_open(&open, None);
        assert_eq!(
            lookup.open_written.take(),
            Some((WrittenIn::Event(String::new()), None)),
            "the press follows the event past a namesake"
        );
        lookup.set_query("another watch");
        lookup.press_open(&open, None);
        assert_eq!(
            lookup.open_written, None,
            "an old reader button cannot open a different note"
        );
        let notes = WrittenSearches::new(&[
            written("Session 3", "The smuglers paid."),
            written("Session 2", "Smugglers hid at the mill."),
            written("Smugglers at the mill", ""),
            written("Mill smugglers", ""),
        ]);
        assert_eq!(
            search_written(&notes, "smugglers"),
            [(2, false), (3, false), (1, false), (0, true)]
        );
        assert_eq!(
            search_written(&notes, "mill smugglers"),
            [(3, false), (2, false), (1, false)]
        );
    }

    /// A small generator, so a generated library is the same on each run.
    struct Seed(u64);

    impl Seed {
        fn next(&mut self, below: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) as usize) % below
        }

        fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
            from[self.next(from.len())]
        }
    }

    /// A World note in memory, as the index keeps one: for a library of any size without files.
    fn note_item(name: &str, body: &str) -> Item {
        Item::plain(
            "",
            world::note_entry(&format!("{name}.md"), name, body.to_owned()),
            String::new(),
            body.to_lowercase(),
            Source::Note(Role::World, None),
        )
    }

    /// A package's entry in memory: an item of Lookup, not of the World list.
    fn entry_item(name: &str, body: &str) -> Item {
        let mut item = note_item(name, body);
        item.source = Source::Entry;
        item.entry.kind = "creature".into();
        item.private = false;
        item
    }

    /// An index of `items` alone, with the search's index made as a load makes it.
    fn index_of(items: Vec<Item>) -> ContentIndex {
        let mut index = ContentIndex {
            items: items.into_iter().map(Arc::new).collect(),
            ..Default::default()
        };
        index.world = Arc::new(
            (0..index.items.len())
                .filter(|&at| index.items[at].in_world())
                .collect(),
        );
        index.index_words();
        index
    }

    #[test]
    fn a_result_shows_the_readable_table_row() {
        let index = index_of(vec![entry_item(
            "Forest",
            "# Forest\n\n<!-- secret\nWolf -->\n\n%% Wolf %%\n\n\
             %%\n## Wolf secret\nHidden words.\n%%\n\n\
             | Roll | Visitor |\n| --- | --- |\n| 4 | **Wolf** |\n\n\
             > [!note]- Splat data (edit in Splat)\n> reason: import\n\n\
             ## Generated\n\n<!-- splat:rolls key=forest dice=1d6 -->\n\nImport record.\n",
        )]);
        assert_eq!(
            (
                index.match_line(0, &["wolf".into()]),
                index.match_line(0, &["import".into()])
            ),
            (Some("4 · Wolf".into()), None)
        );
    }

    /// #1016: the indexed search gives every query the list that ranking every item gives, in
    /// the same order: the built-in content and a generated campaign, for queries of each kind
    /// the ranking knows (a whole name, its start, a word, letters inside a word, words in any
    /// order, a typo in a name or in a note's words, a phrase of a note, marks, a section's
    /// name, one or two letters). The found notes' search is held to its own the same way.
    #[test]
    fn the_indexed_search_finds_what_ranking_every_item_finds() {
        const WORDS: [&str; 24] = [
            "harbor",
            "smugglers",
            "mill",
            "the",
            "of",
            "wolf",
            "werewolf",
            "winter",
            "Ashen",
            "keep",
            "river-gate",
            "(old)",
            "tower",
            "crossing",
            "fire",
            "fireball",
            "Æther",
            "café",
            "x-ray",
            "bridge",
            "salt",
            "storm",
            "wolves",
            "a",
        ];
        let mut seed = Seed(1016);
        let phrase = |seed: &mut Seed, words: usize| -> String {
            (0..words)
                .map(|_| seed.pick(&WORDS))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let mut notes = Vec::new();
        for at in 0..160 {
            let words = 1 + seed.next(3);
            let name = format!("{} {at}", phrase(&mut seed, words));
            let body = (0..4)
                .map(|_| phrase(&mut seed, 6))
                .collect::<Vec<_>>()
                .join(". ");
            notes.push((
                format!("{}.md", name.replace(['(', ')'], "")),
                format!("# {name}\n\n{body}\n"),
            ));
        }
        let paths: Vec<(&str, &str)> = notes
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        let (_dir, campaign) = campaign_with(&paths);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let mut queries: Vec<String> = [
            "",
            "a",
            "w",
            "wo",
            "wolf",
            "Wolf",
            "werewolf",
            "olf",
            "wolf winter",
            "wintr wolf",
            "fireball",
            "fire ball",
            "firebal",
            "potion of healing",
            "healing potion",
            "potoin of healng",
            "the",
            "of the",
            "dragon a",
            "smugglers hide",
            "smuglers",
            "harbor smugglers",
            "-",
            "(",
            "(old",
            "river-",
            "-gate",
            "x-ray",
            "æther",
            "cafe",
            "café",
            "spells",
            "creatures",
            "rules",
            "world",
            "zzzz",
            "  ",
            "harbor 12",
            "12",
        ]
        .iter()
        .map(|query| (*query).to_owned())
        .collect();
        for _ in 0..60 {
            let item = &index.items[seed.next(index.items.len())];
            let name = item.lower.clone();
            let chars: Vec<char> = name.chars().collect();
            let from = seed.next(chars.len().max(1));
            let to = (from + 1 + seed.next(6)).min(chars.len());
            queries.push(name.clone());
            queries.push(chars[from..to].iter().collect());
            queries.push(chars[..to].iter().collect());
            // One letter swapped with the next: a typo.
            let mut typo = chars.clone();
            if typo.len() > 2 {
                let at = from.min(typo.len() - 2);
                typo.swap(at, at + 1);
            }
            queries.push(typo.iter().collect());
            let mut words: Vec<_> = matching::words(&item.lower_body).collect();
            words.sort_unstable();
            words.dedup();
            if let Some(word) = words.get(seed.next(words.len().max(1))) {
                queries.push(format!("{word} {}", name.split(' ').next().unwrap_or("")));
            }
        }
        let mut found = 0;
        let prose: Vec<_> = index
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                item.source == Source::Entry
                    && !matches!(
                        item.entry.kind.as_str(),
                        "world" | "package" | "campaign" | "reference"
                    )
            })
            .map(|(at, item)| (at, crate::body_search::prose(&item.entry).to_lowercase()))
            .collect();
        for query in &queries {
            let every = index.search_typos_every(query, &prose);
            assert_eq!(index.search_typos(query), every, "the query {query:?}");
            found += every.len();
        }
        assert!(found > 1_000, "the queries find something: {found}");
        // The World page's list reads the same index for its words.
        for query in &queries {
            let query = query.trim().to_lowercase();
            assert_eq!(
                index.world_groups(&query),
                index.world_groups_every(&query, &creature_filter::Filter::default()),
                "the World list for {query:?}"
            );
        }
        let written: Vec<Written> = (0..200)
            .map(|at| Written {
                title: format!("Session {at}: {}", phrase(&mut seed, 2)),
                detail: String::new(),
                text: phrase(&mut seed, 30).into(),
                place: WrittenIn::Event(at.to_string()),
            })
            .collect();
        let mut panel = Lookup::default();
        panel.set_written(written.clone());
        let mut changed = written[0].clone();
        changed.title = "A".into();
        changed.text = "No sailors".into();
        for round in 0..2 {
            if round == 1 {
                assert!(panel.replace_written(vec![changed.clone()]));
            }
            for key in ('a'..='z').chain('0'..='9') {
                let query = key.to_string();
                let expected = panel.written.ranked_hits(&index, &query);
                let before = RANKED.get();
                let (hits, _) = panel.written.find(&index, &query);
                assert!(
                    hits.iter().eq(expected),
                    "same hits for {query} including positions and rank"
                );
                assert_eq!(before, RANKED.get(), "no reranking for {query}");
            }
        }
        let written = WrittenSearches::new(&written);
        for query in &queries {
            assert_eq!(
                search_written(&written, query),
                search_written_every(&written, query),
                "the found notes for {query:?}"
            );
        }
    }

    /// #1016, #979: a search ranks only what its words can match. Libraries of one size and of
    /// the design size (100,000 notes; 1,500 sessions and 30,000 timeline events for the found
    /// notes) that differ only in notes the words do not match rank the same results, and no
    /// more: Lookup's search, the found notes' search, and the World page's list.
    #[test]
    fn a_search_ranks_only_what_its_words_can_match() {
        const OTHER: [&str; 8] = ["qzv", "kjx", "vvq", "zkk", "jqqz", "xvk", "qqjj", "zxv"];
        let ranked = |query: &str, search: &dyn Fn(&str) -> usize| {
            let before = RANKED.get();
            let found = search(query);
            (RANKED.get() - before, found)
        };
        let mut counts = Vec::new();
        for (notes, written) in [(1_000, 300), (100_000, 31_500)] {
            let mut seed = Seed(979);
            let other = |seed: &mut Seed| {
                format!(
                    "{}{} {}",
                    seed.pick(&OTHER),
                    seed.next(100),
                    seed.pick(&OTHER)
                )
            };
            // The World list stays at ten notes; only the package entries grow, and every one
            // has a word the World search below also has (`wheel`).
            let mut items: Vec<Item> = (0..notes)
                .map(|_| entry_item(&format!("{} wheel", other(&mut seed)), &other(&mut seed)))
                .collect();
            items.extend((0..6).map(|_| note_item(&other(&mut seed), &other(&mut seed))));
            items.push(note_item("Wheelwright Yard", "Spokes."));
            items.push(note_item("Harbor of Smugglers", "Salt and rope."));
            items.push(note_item("Old Mill", "The smugglers hide here."));
            items.push(note_item("Market", "Smuglers sell here."));
            items.sort_by_cached_key(Item::name_order);
            let index = index_of(items);
            // Link completion needs just the first eight names even when the
            // first letters occur throughout the library. Keep its total exact.
            for query in ["q", "qz", "qzv"] {
                let all = index.search(query);
                let before = RANKED.get();
                let (hits, total) = index.search_best(query, 8);
                let examined = RANKED.get() - before;
                assert!(all.len() > 8);
                assert_eq!(hits, &all[..8], "{query}: the same first eight");
                assert_eq!(total, all.len(), "{query}: include prose matches");
                assert!(
                    examined <= 8,
                    "{query}: ranked {examined} rows for eight names"
                );
            }
            let mut list: Vec<Written> = (0..written)
                .map(|at| Written {
                    title: other(&mut seed),
                    detail: String::new(),
                    text: other(&mut seed).into(),
                    place: WrittenIn::Event(at.to_string()),
                })
                .collect();
            list.push(Written {
                title: "Session 4".into(),
                detail: String::new(),
                text: "The smugglers paid at the mill.".into(),
                place: WrittenIn::Event(String::new()),
            });
            let written = WrittenSearches::new(&list);
            let mut row = Vec::new();
            for query in [
                "smugglers",
                "smuglers",
                "mill",
                "harb",
                "smugglers hide",
                "ill",
            ] {
                let (count, results) = ranked(query, &|query| index.search(query).len());
                assert!(results > 0, "{query:?} finds the notes that have it");
                // The note editor's link picker: the same matches ranked, all counted, and only
                // its best kept, in the search's order.
                let (best_count, all) = ranked(query, &|query| index.search_best(query, 2).1);
                assert_eq!(
                    (best_count, all),
                    (count, results),
                    "{query:?}: the link picker's search ranks the same matches"
                );
                assert_eq!(
                    index.search_best(query, 2).0,
                    index.search(query).into_iter().take(2).collect::<Vec<_>>(),
                    "{query:?}: the link picker keeps the best, in order"
                );
                let (listed, groups) = ranked(query, &|query| {
                    index.world_groups(query).values().map(Vec::len).sum()
                });
                assert!(
                    listed <= 3,
                    "{query:?}: the World list reads its matches only: {listed}"
                );
                let (written_count, written_results) =
                    ranked(query, &|query| search_written(&written, query).len());
                row.push((
                    query,
                    count,
                    results,
                    written_count,
                    written_results,
                    groups,
                ));
            }
            // The World list reads the World notes only: an empty search reads its ten, and a
            // word that every package entry has reads the one World note that has it.
            for (search, most) in [("", 10), ("wheel", 1)] {
                let (listed, _) = ranked(search, &|search| {
                    index.world_groups(search).values().map(Vec::len).sum()
                });
                assert_eq!(
                    listed, most,
                    "{search:?}: the World list reads World notes only"
                );
            }
            if notes == 100_000 {
                let mut panel = Lookup {
                    index: Some(Arc::new(index)),
                    search_context: Some(StateContext::new()),
                    files_checked: true,
                    ..Default::default()
                };
                list.last_mut().unwrap().text = "The old mill".into();
                panel.set_written(list);
                assert!(panel.written.search.get().is_none());
                panel.prepare_written(&StateContext::new());
                panel.open_results();
                panel.set_query("q");
                assert!(panel.search_pending());
                let mut changed = panel.written[0].clone();
                changed.title = "Q".to_owned();
                assert!(panel.replace_written(vec![changed]));
                panel
                    .preparing_written
                    .take()
                    .expect("index past play before typing")
                    .recv()
                    .unwrap();
                panel.wait_for_load();
                panel.finish_search();
                assert!(panel.written.search.get().is_some());
                assert_eq!(
                    panel.reading_written,
                    Some(0),
                    "the pending query followed the new title"
                );
                let panel_view::search_words::SearchState::Ready(matches) = &panel.query.state
                else {
                    panic!("first query finished")
                };
                assert!(matches.hits.len() > 10_000);
                assert!(
                    matches.hits.iter().eq(panel
                        .written
                        .ranked_hits(panel.index.as_deref().unwrap(), "q"))
                );
                assert_eq!(
                    matches.ranked, 0,
                    "even on the worker the first letter uses indexed rows"
                );
                let last = matches.hits.len() - 1;
                assert_eq!(
                    matches
                        .hits
                        .position(&matches.source.index, matches.hits.get(last).unwrap()),
                    Some(last),
                    "restore the last indexed row"
                );
                panel.show_all_results();
                assert!(panel.result_row(panel.match_count() - 1).is_some());
                panel.set_query("wheel");
                panel.set_query("old mill");
                panel.set_written(Vec::new());
                assert!(panel.busy());
                assert!(
                    !panel.results_shown(),
                    "the pending search is not an empty result"
                );
                assert!(panel.search_pending());
                panel.wait_for_load();
                panel.finish_search();
                assert_eq!(
                    panel.match_count(),
                    1,
                    "the earlier session result was discarded"
                );
                let at = panel.current.unwrap();
                assert_eq!(
                    panel.index.as_ref().unwrap().items[at].entry.name,
                    "Old Mill"
                );
                panel.set_query("wheel");
                panel.accept_search();
                panel.wait_for_load();
                panel.finish_search();
                assert_eq!(
                    (
                        panel.match_count() > 1,
                        panel.results_shown(),
                        panel.take_focus_search()
                    ),
                    (true, false, SearchFocus::Reader),
                    "Enter waits for the new reader and folds the matching rows"
                );
                panel.set_query("old mill");
                panel.accept_search();
                panel.set_query("smugglers");
                panel.wait_for_load();
                panel.finish_search();
                assert_eq!(
                    (panel.results_shown(), panel.take_focus_search()),
                    (true, SearchFocus::Keep),
                    "replacement cancels Enter"
                );
                panel.set_query("old mill");
                panel.accept_search();
                assert!(panel.cancel_accept());
                panel.wait_for_load();
                panel.finish_search();
                assert_eq!(
                    panel.take_focus_search(),
                    SearchFocus::Keep,
                    "Escape cancels Enter"
                );
                panel.set_query("wheel");
                assert!(panel.search_pending() && !panel.results_shown());
                panel.navigate(at + 1);
                panel.wait_for_load();
                panel.finish_search();
                assert_eq!(panel.current, Some(at + 1));
                assert!(panel.match_count() > 0);
                // A file refresh while a query is pending replaces the positions
                // but must still open the best match in the new snapshot.
                panel.set_query("old mill");
                panel.index = Some(Arc::new(panel.index.as_ref().unwrap().copy_for_change()));
                panel.finish_search();
                assert!(panel.busy(), "the pending query follows a file refresh");
                panel.wait_for_load();
                panel.finish_search();
                assert_eq!(panel.current, Some(at));
                panel.set_query("zzzxqnomatch");
                panel.accept_search();
                assert!(panel.search_pending());
                panel.show();
                panel.close();
                panel.wait_for_load();
                panel.finish_search();
                assert_eq!(
                    panel.current,
                    Some(at),
                    "a closed search cannot move the reader"
                );
                panel.set_query("mill");
                panel.clear_search();
                assert!(!panel.busy());
                panel.finish_search();
                assert!(panel.current.is_none());
                panel.set_query("zzzxqnomatch");
                panel.accept_search();
                panel.wait_for_load();
                panel.finish_search();
                assert!(panel.results_shown() && panel.match_count() == 0);
                assert!(!panel.search_pending());
            }
            counts.push(row);
        }
        for (
            (query, small, results, w_small, w_results, groups),
            (_, big, big_results, w_big, w_big_results, big_groups),
        ) in counts[0].iter().zip(&counts[1])
        {
            assert_eq!(
                (big, big_results, w_big, w_big_results, big_groups),
                (small, results, w_small, w_results, groups),
                "{query:?}: notes its words do not match cost nothing more"
            );
            assert!(
                *small <= 3 && *w_small <= 1,
                "{query:?} ranks its matches only: {small}, {w_small}"
            );
        }
        // The World list's filter reads only the notes of its narrowest fact, and its choices
        // come from the facts' index: lists of 100 and of 20,000 World notes that differ only in
        // notes of another type, each with a tag of its own, read the same three notes, alone
        // and with a search, and look up the same fact values. A status in three spellings is one
        // value.
        let mut reads = Vec::new();
        let mut values_read = Vec::new();
        let with = |mut item: Item, status: Option<&str>, tag: String| {
            use serde_yaml_ng::{Mapping, Value};
            let mut world = Mapping::new();
            world.insert(
                "type".into(),
                crate::world::world_type(&item.entry).as_str().into(),
            );
            if let Some(status) = status {
                world.insert("status".into(), status.into());
            }
            let mut fields = Mapping::new();
            fields.insert("splat_world".into(), world.into());
            fields.insert("tags".into(), vec![Value::from(tag)].into());
            item.entry.fields = fields.into();
            item
        };
        for others in [100, 20_000] {
            let mut items: Vec<Item> = (0..others)
                .map(|at| {
                    let item = typed_item(&format!("Banner {at}"), "Keeps the gate.", "faction");
                    with(item, None, format!("banner-{at}"))
                })
                .collect();
            items.extend((0..3).map(|at| {
                let item = typed_item(&format!("Guard {at}"), "Keeps the gate.", "npc");
                let status = ["Missing", "missing ", "MISSING"][at];
                with(item, Some(status), "guard".to_owned())
            }));
            let index = index_of(items);
            let mut filter = creature_filter::Filter::default();
            filter.toggle(creature_filter::Facet::WorldType, "NPC");
            filter.toggle(creature_filter::Facet::WorldTag, "Guard");
            let looked_up = || creature_filter::FACT_VALUES_READ.with(std::cell::Cell::get);
            let from = looked_up();
            assert_eq!(
                ranked("type:npc gate", &|query| index.search(query).len()),
                (3, 3),
                "a typed filter reads only the three guards, even for a word every note contains"
            );
            let mut row = Vec::new();
            for search in ["", "gate"] {
                let (read, found) = ranked(search, &|search| {
                    index
                        .world_groups_filtered(search, &filter)
                        .values()
                        .map(Vec::len)
                        .sum()
                });
                assert_eq!(found, 3, "{search:?}: the filter keeps the three guards");
                assert_eq!(
                    index.world_groups_filtered(search, &filter),
                    index.world_groups_every(search, &filter),
                    "{search:?}: the indexed filter finds what reading every note finds"
                );
                row.push(read);
            }
            assert_eq!(
                index.world_choices()[&creature_filter::Facet::WorldType],
                [("Faction".to_owned(), others), ("NPC".to_owned(), 3)],
                "the choices count each type's notes"
            );
            assert_eq!(
                *index.world_choices(),
                creature_filter::choices(&index.world_facets),
                "the index's choices are those of every note's facts"
            );
            values_read.push(looked_up() - from);
            assert_eq!(
                index.world_choices()[&creature_filter::Facet::WorldStatus],
                [("Missing".to_owned(), 3)],
                "one status in three spellings is one choice"
            );
            let mut missing = creature_filter::Filter::default();
            missing.toggle(creature_filter::Facet::WorldStatus, "Missing");
            assert_eq!(
                index
                    .world_groups_filtered("", &missing)
                    .values()
                    .map(Vec::len)
                    .sum::<usize>(),
                3,
                "the one status keeps the three guards"
            );
            reads.push(row);
        }
        assert_eq!(
            values_read[0], values_read[1],
            "a chosen value is looked up, not found in a walk of every value: {values_read:?}"
        );
        assert_eq!(
            reads[0], reads[1],
            "notes of another type cost nothing more"
        );
        assert!(
            reads[0].iter().all(|&read| read == 3),
            "the filter reads its three notes: {reads:?}"
        );
    }

    /// A World entry of type `kind` in memory, as the World list reads one.
    fn typed_item(name: &str, body: &str, kind: &str) -> Item {
        let mut item = note_item(name, body);
        item.entry.kind = "world".into();
        let mut world = serde_yaml_ng::Mapping::new();
        world.insert("type".into(), kind.into());
        let mut fields = serde_yaml_ng::Mapping::new();
        fields.insert("splat_world".into(), world.into());
        item.entry.fields = fields.into();
        item
    }

    #[test]
    fn plain_properties_follow_the_front_matter() {
        use world::properties::PARSED;
        let path = "Pier.md";
        let (_dir, campaign) = campaign_with(&[(path, "---\ntags: [old]\n---\nPort.\n")]);
        let start = PARSED.get();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let read = |index: &ContentIndex| {
            let item = &index.items[index.at_path(path).unwrap()];
            item.properties()
                .map(|properties| properties.rows().to_vec())
                .unwrap_or_default()
        };
        let write = |tags: &str| {
            std::fs::write(
                campaign.path.join(path),
                format!("---\ntags: {tags}\n---\nQuay.\n"),
            )
            .unwrap();
        };
        write("[old]");
        let index = ContentIndex::load_after(&[], Some(&campaign), Some(&index)).unwrap();
        assert_eq!(read(&index)[0].1, ["old"]);
        assert_eq!(
            PARSED.get() - start,
            1,
            "a body edit reuses the parsed properties"
        );
        let follow = |index: &ContentIndex| {
            index
                .followed(&[path.to_owned()].into_iter().collect())
                .unwrap()
        };
        write("[new]");
        let index = follow(&index);
        assert_eq!(read(&index)[0].1, ["new"]);
        let index = follow(&index);
        assert_eq!(PARSED.get() - start, 2, "a repeated follow reads no YAML");
        write("[bad");
        let index = follow(&index);
        assert!(read(&index).is_empty());
        let index = ContentIndex::load_after(&[], Some(&campaign), Some(&index)).unwrap();
        assert_eq!(PARSED.get() - start, 3, "the failed parse is kept too");
        write("[new]");
        let index = follow(&index);
        assert_eq!(read(&index)[0].1, ["new"]);
        assert_eq!(PARSED.get() - start, 4);
        write("[new]\naliases: [Quay]");
        let index = follow(&index);
        assert_eq!(read(&index)[1].1, ["Quay"]);
        assert_eq!(
            PARSED.get() - start,
            5,
            "a changed alias reloads without a second parse"
        );
    }

    /// World's picker lists are made with the index, from the last load's: a body edit indexes
    /// no name of them, and a rename sets only its rows and is found by its
    /// new name, at two sizes.
    #[test]
    fn world_picker_lists_follow_the_last_load() {
        use splat_content::matching::NAMES_TESTED;
        let note = |n: usize, name: &str, body: &str| {
            format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: {name}\nsplat_type: npc\n---\n\n# {name}\n\n{body}\n",
                Uuid::from_u128(n as u128 + 1)
            )
        };
        let indexed = || NAMES_TESTED.with(std::cell::Cell::get);
        for size in [40, 400] {
            let texts: Vec<(String, String)> = (0..size)
                .map(|n| {
                    (
                        format!("NPCs/Npc {n}.md"),
                        note(n, &format!("Npc {n}"), "Keeps the yard."),
                    )
                })
                .collect();
            let refs: Vec<(&str, &str)> = texts
                .iter()
                .map(|(p, t)| (p.as_str(), t.as_str()))
                .collect();
            let (_dir, campaign) = campaign_with(&refs);
            let at = indexed();
            let first = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let fresh = indexed() - at;
            let lists = |index: &ContentIndex| {
                let choices = index.world_lists();
                let filters: usize = filters::Op::ALL
                    .iter()
                    .map(|&op| index.filter_options(op).len())
                    .sum();
                choices.notes.len()
                    + choices.members.len()
                    + choices.places.len()
                    + choices.creatures.len()
                    + filters
            };
            assert_eq!(first.world_lists().notes.len(), size);
            // World and equally ranked Lookup hits share the Library's number order.
            let expected: Vec<_> = (0..size).map(|n| format!("Npc {n}")).collect();
            let name = |at: usize| first.items[at].entry.name.as_str();
            let world: Vec<_> = first.world_groups("npc")[&(0, "NPCs".into())]
                .iter()
                .map(|&(at, _)| name(at))
                .collect();
            let lookup: Vec<_> = first
                .search("npc")
                .into_iter()
                .filter(|&at| first.items[at].is_private())
                .map(name)
                .collect();
            assert_eq!(world, expected);
            assert_eq!(lookup, expected);
            let write = |name: &str, body: &str| {
                std::fs::write(campaign.path.join("NPCs/Npc 3.md"), note(3, name, body)).unwrap();
            };
            write("Npc 3", "Keeps the gate now.");
            let at = indexed();
            let second = ContentIndex::load_after(&[], Some(&campaign), Some(&first)).unwrap();
            assert_eq!(
                fresh - (indexed() - at),
                lists(&second),
                "{size}: a body edit indexes no name of the picker lists"
            );
            // A name that keeps the note's place in the name order (`Npc 3 Renamed` still sorts
            // before `Npc 4`); one that moves it makes the list again, once, on this thread.
            write("Npc 3 Renamed", "Keeps the gate now.");
            let at = indexed();
            let third = ContentIndex::load_after(&[], Some(&campaign), Some(&second)).unwrap();
            assert_eq!(
                fresh - (indexed() - at),
                lists(&third),
                "{size}: a rename sets its rows and indexes no other name"
            );
            let found = third.world_lists().notes.find("renamed", &[]);
            assert_eq!(found.len(), 1, "{size}: the new name is found");
        }
    }

    #[test]
    fn the_creature_picker_puts_a_typo_last() {
        let index = ContentIndex::load(&[], None).unwrap();
        let names: Vec<String> = index
            .creatures_matching("wolf", 50)
            .into_iter()
            .map(|at| index.items[at].entry.name.clone())
            .collect();
        assert_eq!(names[0], "Wolf");
        // M3: World's creature pickers list the one creature order: Werewolf before Winter
        // Wolf, as Lookup and the encounter editor list them.
        let held: Vec<&str> = names
            .iter()
            .map(String::as_str)
            .filter(|name| ["Dire Wolf", "Werewolf", "Winter Wolf"].contains(name))
            .collect();
        assert_eq!(held, ["Dire Wolf", "Werewolf", "Winter Wolf"]);
        let typo = names
            .iter()
            .position(|name| !name.to_lowercase().contains("wolf"));
        if let Some(typo) = typo {
            assert!(
                names[typo..]
                    .iter()
                    .all(|name| !name.to_lowercase().contains("wolf"))
            );
        }
        let typo = index.creatures_matching("wolff", 5);
        assert!(index.items[typo[0]].entry.name.contains("Wolf"));
    }

    #[test]
    fn a_typo_in_note_text_comes_last() {
        let (_dir, campaign) = campaign_with(&[
            ("Harbor.md", "# Harbor\n\nThe smugglers hide here.\n"),
            ("Smuggler Den.md", "# Smuggler Den\n\nA quiet room.\n"),
            ("Market.md", "# Market\n\nSmuglers sell here.\n"),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let names = |query: &str| -> Vec<String> {
            index
                .search(query)
                .into_iter()
                .filter(|&at| index.items[at].is_private())
                .map(|at| index.items[at].entry.name.clone())
                .collect()
        };
        // Words as typed in a note, then a typo in a name, then a typo in a note.
        assert_eq!(names("smugglers"), ["Harbor", "Smuggler Den", "Market"]);
        assert_eq!(names("hide smugglers"), ["Harbor"]);
    }

    #[test]
    fn wiki_links_share_campaign_scope_aliases_headings_and_reference_keys() {
        let (dir, campaign) = campaign_with(&[
            ("Place.md", "# Place\n\n## Door\n"),
            ("Other/Place.md", "# Place\n"),
        ]);
        let text = crate::library::note_text("Campaign rule", "rule", None);
        let rule = Entry::parse("Rule.md", &text).unwrap();
        std::fs::write(dir.path().join("Rule.md"), text).unwrap();
        let aliased = entry_note(
            Uuid::new_v4(),
            "Harbour",
            "  type: location\n  aliases: [Docks]",
        );
        std::fs::write(dir.path().join("Harbour.md"), aliased).unwrap();
        // Plain notes, which Splat did not write: one alias as one string, a tag, and a second
        // note whose properties do not parse.
        std::fs::write(
            dir.path().join("Gull Tower.md"),
            "---\naliases: Lighthouse\ntags: [saltwatch]\n---\n# Gull Tower\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("Broken.md"),
            "---\naliases: Lighthouse\ntags: harbor: north\n---\n# Broken\nKept words.\n",
        )
        .unwrap();
        for image in ["Maps/Old/keep.png", "Cellar/map.png", "Castle/map.png"] {
            let file = dir.path().join(image);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, b"png").unwrap();
        }
        let mut index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert!(
            matches!(index.resolve_link("Docks", None), Go::Item(at, _) if index.items[at].entry.name == "Harbour")
        );
        assert!(
            matches!(index.resolve_link("lighthouse", None), Go::Item(at, _) if index.items[at].entry.name == "Gull Tower"),
            "a plain note's alias names it"
        );
        let found: Vec<&str> = index
            .search("saltwatch")
            .into_iter()
            .map(|at| index.items[at].entry.name.as_str())
            .collect();
        assert_eq!(found, ["Gull Tower"], "a plain note's tag is found");
        // The note whose properties do not parse opens, and its fault names it.
        let broken = index
            .items
            .iter()
            .find(|item| item.entry.name == "Broken")
            .unwrap();
        assert!(broken.entry.body.contains("Kept words."));
        assert_eq!(
            index
                .errors
                .iter()
                .filter(|error| error.starts_with(
                    "Broken.md: The properties at the top of this note cannot be read (line 3)."
                ))
                .count(),
            1,
            "{:?}",
            index.errors
        );
        assert!(
            matches!(index.resolve_link("#Door", Some(&NoteFile::of(&rule))), Go::Own(Some(heading)) if heading == "Door"),
            "a link to a heading keeps it"
        );
        assert!(
            matches!(index.resolve_link("#^door-1", Some(&NoteFile::of(&rule))), Go::Own(Some(heading)) if heading == "^door-1")
        );
        assert!(
            matches!(index.resolve_link("Place#Door", Some(&NoteFile::of(&rule))), Go::Many(found, _) if found.len() == 2)
        );
        assert!(matches!(
            index.resolve_link("Campaign rule|these words", None),
            Go::Item(..)
        ));
        assert!(matches!(
            index.resolve_link("dnd2024:spells/fire_bolt", None),
            Go::Item(..)
        ));
        let at = index
            .items
            .iter()
            .position(|item| item.entry.name == "Campaign rule")
            .unwrap();
        index.usable.as_mut().unwrap().remove(&rule.id);
        assert!(matches!(
            index.resolve_link("Campaign rule", None),
            Go::Missing(_)
        ));
        assert!(
            matches!(index.resolve_link(&rule.id.to_string(), None), Go::Item(position, _) if position == at)
        );
        // The link picker still finds such a Library entry (one the campaign does not use), and
        // the link it writes reads back to it, by its key or id.
        assert!(index.search_best("campaign rule", 8).0.contains(&at));
        let link = index.link_to(at);
        let target = link
            .trim_start_matches("[[")
            .split(['|', ']'])
            .next()
            .unwrap();
        assert!(
            matches!(index.resolve_link(target, None), Go::Item(position, _) if position == at),
            "{link} reads back to the Library entry"
        );
        // A wiki link to nothing goes to `splat-missing:`, one to a note to the note.
        let destination = |target: &str| match index.wiki_link(target, false, None) {
            WikiLink::Link { destination, .. } => destination,
            WikiLink::Words(words) => panic!("{target} is a link, not {words}"),
        };
        assert_eq!(destination("Gone"), "splat-missing:Gone");
        assert_eq!(destination("Lost"), "splat-missing:Lost");
        assert_eq!(destination("Place#Door"), "splat-note:Place#Door");
        // An embedded image is found as the saved rewrite finds it: a short name that one image
        // has shows that image; one that two have, or none, says so.
        assert_eq!(
            index.wiki_link("keep.png", true, None),
            WikiLink::Link {
                destination: format!(
                    "splat-file:{}",
                    dir.path().join("Maps/Old/keep.png").display()
                ),
                words: "image".into(),
            },
            "a short embed shows the one image with that name"
        );
        assert_eq!(
            index.wiki_link("map.png", true, None),
            WikiLink::Words("(Two images are named map.png. Write the folder in the link.)".into())
        );
        assert_eq!(
            index.wiki_link("Attic/map.png", true, None),
            WikiLink::Words("(Image not found: Attic/map.png)".into())
        );
        // A destination written in the note itself to nothing is marked the same way.
        assert_eq!(
            index.reader_destination("splat-note:Gone", None),
            "splat-missing:Gone"
        );
        assert_eq!(
            index.reader_destination("splat-note:Place", None),
            "splat-note:Place"
        );
    }

    /// #1095, #1148: one rule says which note a link's words lead to. One table of link forms
    /// goes through Lookup (and the rename writer, which asks it) and through the use index,
    /// and each gives the same note. A name that a campaign copy and its original share
    /// opens the copy.
    #[test]
    fn one_link_rule_for_lookup_and_the_use_index() {
        use crate::content_workspace::{EntryRef, PackageSelection, Selection};
        let (dir, campaign) = campaign_with(&[]);
        let plain = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let original = plain
            .items
            .iter()
            .find(|item| item.entry.name == "Wolf" && item.entry.kind == "creature")
            .map(|item| item.entry.clone())
            .unwrap();
        let key = original.key.clone().unwrap();
        let copy = splat::content::formats::patch_model(
            &crate::library::note_text("Wolf", "creature", None),
            &[
                (
                    "splat_origin",
                    Some(serde_yaml_ng::from_str(&format!("{{key: '{key}'}}")).unwrap()),
                ),
                (
                    "aliases",
                    Some(serde_yaml_ng::from_str("[Pack Hunter, Écho Runner]").unwrap()),
                ),
            ],
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("Beasts")).unwrap();
        std::fs::write(dir.path().join("Beasts/Grey Wolf.md"), &copy).unwrap();
        let copy = Entry::parse("Beasts/Grey Wolf.md", &copy).unwrap();
        let forms = [
            ("By id", format!("[[{}]]", original.id), original.id),
            ("By key", format!("[[{key}|the wolf]]"), original.id),
            ("By name", "[[Wolf]]".to_owned(), copy.id),
            ("By heading", "[[wolf#Actions]]".to_owned(), copy.id),
            ("By embed", "![[Wolf]]".to_owned(), copy.id),
            ("By file name", "[[Grey Wolf]]".to_owned(), copy.id),
            ("By path", "[[Beasts/Grey Wolf.md]]".to_owned(), copy.id),
            ("By alias", "[[pack hunter]]".to_owned(), copy.id),
            // #1172: one case fold for link words and aliases, also for a capital outside ASCII.
            (
                "By alias in other case",
                "[[écho RUNNER]]".to_owned(),
                copy.id,
            ),
            ("Copy by id", format!("[[{}]]", copy.id), copy.id),
        ];
        for (name, link, _) in &forms {
            std::fs::write(
                dir.path().join(format!("{name}.md")),
                format!("# {name}\n\nSee {link}.\n"),
            )
            .unwrap();
        }
        let mut index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        // The campaign can use the original too, so its name is a link target.
        index.usable.as_mut().unwrap().insert(original.id);
        let index = Arc::new(index);
        let mut lookup = Lookup {
            index: Some(Arc::clone(&index)),
            ..Default::default()
        };
        for (name, link, expected) in &forms {
            let target = link.trim_start_matches('!');
            let target = &target[2..target.len() - 2];
            assert!(
                matches!(index.resolve_link(target, None), Go::Item(at, _) if index.items[at].entry.id == *expected),
                "{name}: {target} leads to another note, or to none or several"
            );
            // #1172: a session's or a plan's link press (`Destination::of_link`) opens the same
            // note.
            lookup.current = None;
            assert!(
                lookup.open_destination(&card::Destination::of_link(Some(&*index), target)),
                "{name}: a session link opens nothing"
            );
            assert_eq!(
                lookup.current.map(|at| index.items[at].entry.id),
                Some(*expected),
                "{name}: from a session, {target} opens another note"
            );
        }
        // A requirement by that alias, read by a load (`formats::Readable`), folds the same way.
        let needs = splat::content::formats::patch_model(
            &crate::library::note_text("Runner Trail", "rule", None),
            &[(
                "splat_requires",
                Some(serde_yaml_ng::from_str("['[[ÉCHO runner]]']").unwrap()),
            )],
        )
        .unwrap();
        let needs_id = Entry::parse("Runner Trail.md", &needs).unwrap().id;
        std::fs::write(dir.path().join("Runner Trail.md"), needs).unwrap();
        let loaded = Catalogue::load(&[], Some(&campaign)).unwrap();
        assert!(
            matches!(
                splat::content::required_references(&loaded.entries[&needs_id].entry),
                splat::content::Requirements::Known(found) if found == [splat::content::Reference::Id(copy.id)]
            ),
            "a requirement by a non-ASCII alias in another case finds the copy"
        );
        std::fs::remove_file(dir.path().join("Runner Trail.md")).unwrap();
        // The reverse: the DM shares a campaign entry into a package under the same name, and
        // the package's copy names it as its origin. Only the campaign's own copy wins, so
        // the name is a choice of both.
        let watch = crate::library::note_text("Watch House", "creature", None);
        let watch_id = Entry::parse("Watch House.md", &watch).unwrap().id;
        std::fs::write(dir.path().join("Watch House.md"), &watch).unwrap();
        let shelf = tempfile::tempdir().unwrap();
        let book = Uuid::new_v4();
        std::fs::write(
            shelf.path().join("Package.md"),
            splat::content::formats::fixture(
                "Package.md",
                &format!(
                    "splat_id: {book}\nsplat_kind: package\nsplat_name: Harbor Book\nsplat_namespace: harbor_book\n"
                ),
                "\n# Harbor Book\n",
            )
            .unwrap(),
        )
        .unwrap();
        let shared = splat::content::formats::patch_model(
            &crate::library::note_text("Watch House", "creature", None),
            &[(
                "splat_origin",
                Some(serde_yaml_ng::from_str(&format!("{{id: '{watch_id}'}}")).unwrap()),
            )],
        )
        .unwrap();
        let shared_id = Entry::parse("Watch House.md", &shared).unwrap().id;
        std::fs::write(shelf.path().join("Watch House.md"), shared).unwrap();
        let modules = [Module {
            id: book,
            name: "Harbor Book".into(),
            path: shelf.path().to_owned(),
        }];
        let mut shelved = ContentIndex::load(&modules, Some(&campaign)).unwrap();
        shelved.usable.as_mut().unwrap().insert(shared_id);
        let Go::Many(found, _) = shelved.resolve_link("Watch House", None) else {
            panic!("a package's copy and the campaign's entry are a choice");
        };
        let mut found: Vec<Uuid> = found.iter().map(|&at| shelved.items[at].entry.id).collect();
        found.sort();
        let mut both = vec![watch_id, shared_id];
        both.sort();
        assert_eq!(found, both);
        std::fs::remove_file(dir.path().join("Watch House.md")).unwrap();

        // The use index: the notes that use the original are those whose link leads to it.
        let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
        let selection = PackageSelection {
            name: None,
            package: EntryRef::id(catalogue.entries[&original.id].owner),
            selection: Selection::Selected {
                entries: vec![EntryRef::id(original.id)],
            },
        };
        let users = selection.campaign_users(&catalogue, catalogue.campaign_files.as_deref(), None);
        let users: Vec<&str> = users.notes.iter().map(|(_, name)| name.as_str()).collect();
        let expected: Vec<&str> = forms
            .iter()
            .filter(|(_, _, leads)| *leads == original.id)
            .map(|(name, _, _)| *name)
            .collect();
        assert_eq!(users, expected);
    }

    /// Link names come from a map built with the index. They must find exactly what a search
    /// of every item found, whatever the case, file name, alias or campaign scope.
    #[test]
    fn link_names_find_what_a_search_of_every_item_finds() {
        fn search(index: &ContentIndex, key: &str) -> Vec<usize> {
            index
                .items
                .iter()
                .enumerate()
                .filter(|(_, item)| {
                    if matches!(item.source, Source::Heading(..)) {
                        return false;
                    }
                    if !item.is_world_note()
                        && index
                            .usable
                            .as_ref()
                            .is_some_and(|usable| !usable.contains(&item.entry.id))
                    {
                        return false;
                    }
                    item.lower == key
                        || item.file_keys().contains(&key.to_owned())
                        || world::aliases(&item.entry)
                            .iter()
                            // #1172: the one case fold (`ÉLAN` is `élan`).
                            .any(|alias| splat::content::links::fold(alias) == *key)
                })
                .map(|(at, _)| at)
                .collect()
        }
        let (dir, campaign) = campaign_with(&[
            ("Place.md", "# Place\n\n## Door\n"),
            ("Other/Place.md", "# Place\n"),
            ("Wolf.md", "# Wolf\n\nOur own wolf.\n"),
        ]);
        let text = crate::library::note_text("Campaign rule", "rule", None);
        let rule = Entry::parse("Rule.md", &text).unwrap();
        std::fs::write(dir.path().join("Rule.md"), text).unwrap();
        for (name, aliases) in [
            ("Harbour", "[Docks, The OLD Quay]"),
            ("Élan Keep", "[ÉLAN, Keep of Élan]"),
            ("Twin", "[Harbour]"),
        ] {
            std::fs::write(
                dir.path().join(format!("{name}.md")),
                entry_note(
                    Uuid::new_v4(),
                    name,
                    &format!("  type: location\n  aliases: {aliases}"),
                ),
            )
            .unwrap();
        }
        let mut index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        index.usable.as_mut().unwrap().remove(&rule.id);
        let mut keys = vec![
            "missing".to_owned(),
            "door".to_owned(),
            "élan".to_owned(),
            "the old quay".to_owned(),
        ];
        for item in &index.items {
            keys.push(item.lower.clone());
            keys.extend(item.file_keys());
            keys.extend(
                world::aliases(&item.entry)
                    .into_iter()
                    .map(str::to_lowercase),
            );
        }
        let mut shared = 0;
        for key in &keys {
            let found = index.named(key);
            assert_eq!(found, search(&index, key), "{key:?}");
            shared += usize::from(found.len() > 1);
        }
        assert!(shared > 0, "Some names must lead to more than one item");
        assert!(index.named("campaign rule").is_empty());
        assert!(index.named("door").is_empty());
    }

    /// An entry a row hands on is found again by its folder and file (`at_entry_file`): of two
    /// packages that hold one path under one id, only the copy the index reads is that entry,
    /// and the other says why; of two campaign copies of one World note, each file is its own;
    /// a heading's file and heading find that heading's item.
    #[test]
    fn an_entry_file_finds_its_own_file_or_says_why() {
        let id = Uuid::new_v4();
        let guard = splat::content::formats::fixture(
            "Fixture.md",
            &format!(
                "splat_id: {id}\nsplat_kind: creature\nsplat_name: Guard\nsplat_creature: {{size: medium, type: humanoid}}\nsplat_stats:\n  max_hp: {{value: 11}}\n  armor_class: {{value: 16}}\n"
            ),
            "",
        )
        .expect("schema-2 fixture");
        let shelves = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        let modules: Vec<Module> = shelves
            .iter()
            .enumerate()
            .map(|(n, shelf)| {
                std::fs::create_dir_all(shelf.path().join("Creatures")).unwrap();
                std::fs::write(shelf.path().join("Creatures/Guard.md"), &guard).unwrap();
                Module {
                    id: Uuid::new_v4(),
                    name: format!("Shelf {n}"),
                    path: shelf.path().to_owned(),
                }
            })
            .collect();
        let note = Uuid::new_v4();
        let keep = world_file(note, "Keep", "  type: location\n", "Stone walls.\n");
        let (_dir, campaign) = campaign_with(&[
            ("Keep.md", &keep),
            ("Keep copy.md", &keep),
            ("Gate.md", "# Gate\n\n## Floodgate\n\nRust.\n"),
        ]);
        let index = ContentIndex::load(&modules, Some(&campaign)).unwrap();
        let file = |folder: Folder, path: &str, heading: Option<&str>| EntryFile {
            folder,
            path: path.to_owned(),
            id: match path {
                "Gate.md" => world::note_id(path),
                "Keep.md" | "Keep copy.md" => note,
                _ => id,
            },
            heading: heading.map(str::to_owned),
        };
        let found: Vec<Result<usize, String>> = modules
            .iter()
            .map(|module| {
                index.at_entry_file(&file(
                    Folder::Package(module.id),
                    "Creatures/Guard.md",
                    None,
                ))
            })
            .collect();
        let read = found
            .iter()
            .filter_map(|found| found.as_ref().ok())
            .collect::<Vec<_>>();
        assert_eq!(read.len(), 1, "one package's copy is the entry: {found:?}");
        assert_eq!(index.items[*read[0]].entry.id, id);
        assert!(
            found.iter().any(|found| found
                .as_ref()
                .is_err_and(|why| why.starts_with("Another file claims"))),
            "the other copy says why: {found:?}"
        );
        for path in ["Keep.md", "Keep copy.md"] {
            let at = index
                .at_entry_file(&file(Folder::Campaign, path, None))
                .unwrap_or_else(|why| panic!("{path}: {why}"));
            assert_eq!(
                index.items[at].entry.path, path,
                "each copy is its own file"
            );
        }
        let mut replaced = file(Folder::Campaign, "Gate.md", None);
        replaced.id = note;
        assert!(
            index.at_entry_file(&replaced).is_err(),
            "a path cannot transfer an old press to a different file"
        );
        let heading = index
            .at_entry_file(&file(Folder::Campaign, "Gate.md", Some("Floodgate")))
            .unwrap_or_else(|why| panic!("Gate.md#Floodgate: {why}"));
        assert_eq!(
            index
                .entry_file(heading)
                .map(|again| (again.path, again.heading)),
            Some(("Gate.md".to_owned(), Some("Floodgate".to_owned()))),
            "a heading's item hands on its own note's file and heading"
        );
        assert!(
            index
                .at_entry_file(&file(Folder::Campaign, "Gate.md", Some("Gone")))
                .is_err_and(|why| why.contains("Gone")),
            "a heading that is gone says so"
        );
        let mut lookup = Lookup {
            index: Some(Arc::new(index)),
            campaign: Some(campaign.clone()),
            ..Default::default()
        };
        lookup.set_query("Floodgate");
        let target = lookup.reader_target().expect("the matching section");
        lookup.press_open(&target, None);
        let opened = lookup.open_in_library.take().expect("Open in World").file;
        assert_eq!(opened, file(Folder::Campaign, "Gate.md", Some("Floodgate")));
        lookup.clear_search();
        std::fs::write(campaign.path.join("Gate.md"), "# Gate\n\nRust.\n").unwrap();
        lookup.index = Some(Arc::new(
            ContentIndex::load(&modules, Some(&campaign)).unwrap(),
        ));
        lookup.go(Step::Back);
        assert_eq!(
            lookup.reading_file(),
            Some(file(Folder::Campaign, "Gate.md", None))
        );
        lookup.press_open(&target, None);
        assert!(
            lookup.open_in_library.is_none(),
            "a stale press cannot transfer the lost section"
        );
    }

    #[test]
    fn a_result_links_by_name_when_that_finds_it_and_exactly_when_not() {
        let (_dir, campaign) = campaign_with(&[
            (
                "Powers/Verori.md",
                "# Verori\n\n## Culture\n\n## Fire | Ice\n\n## Room #3\n\n## [Secret] door\n\n## Bell ^ref\n\n## Rest:  Day\u{a0}2\n\n## Straße #1|b\n\n## #\n",
            ),
            ("A/Twin.md", "One\n"),
            ("B/Twin.md", "Two\n"),
        ]);
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let link = |query: &str| index.link_to(index.search(query)[0]);
        assert_eq!(link("verori"), "[[Verori]]");
        assert_eq!(link("culture"), "[[Verori#Culture]]");
        // A heading a link cannot hold as it is is named by its link words, and reads back.
        assert_eq!(
            index.items[index.search("fire | ice")[0]].entry.name,
            "Fire | Ice"
        );
        assert_eq!(link("fire | ice"), "[[Verori#Fire Ice]]");
        // Round trip, by the Reader's rule: every heading's link leads to its note, and its
        // heading's key is the heading's own (`LinkHeading`, what the Reader's jump compares).
        // A heading of link breaks only (`#`) links to its note.
        use crate::note_draft::headings::LinkHeading;
        let verori = index.position(world::note_id("Powers/Verori.md")).unwrap();
        let mut checked = 0;
        for heading in [
            "Culture",
            "Fire | Ice",
            "Room #3",
            "[Secret] door",
            "Bell ^ref",
            "Rest:  Day\u{a0}2",
            "Straße #1|b",
            "#",
        ] {
            let Some(at) = (0..index.items.len()).find(|&at| {
                matches!(&index.items[at].source, Source::Heading(_, words) if words == heading)
            }) else {
                continue;
            };
            checked += 1;
            let link = index.link_to(at);
            let (target, _) = link
                .trim_start_matches("[[")
                .trim_end_matches("]]")
                .split_once('|')
                .unwrap_or((link.trim_start_matches("[[").trim_end_matches("]]"), ""));
            match index.resolve_link(target, None) {
                Go::Item(found, None) if heading == "#" => assert_eq!(found, verori, "{link}"),
                Go::Item(found, Some(words)) => {
                    assert_eq!(found, verori, "{link}");
                    assert_eq!(
                        LinkHeading::of_link(&words),
                        LinkHeading::heading(heading),
                        "{link} reads back to the heading {heading:?}"
                    );
                }
                _ => panic!("{link} does not lead to {heading:?}"),
            }
        }
        assert!(checked >= 7, "the headings were found as items: {checked}");
        // Links already in the DM's notes, as Obsidian writes them for these headings, jump to
        // them: the marks a link cannot hold are blanks there too.
        for (written, heading) in [
            ("Verori#Room 3", "Room #3"),
            ("Verori#Fire Ice", "Fire | Ice"),
            ("Verori#Secret door", "[Secret] door"),
            ("verori#room 3", "Room #3"),
        ] {
            match index.resolve_link(written, None) {
                Go::Item(found, Some(words)) => {
                    assert_eq!(found, verori, "{written}");
                    assert_eq!(
                        LinkHeading::of_link(&words),
                        LinkHeading::heading(heading),
                        "[[{written}]] jumps to {heading:?}"
                    );
                }
                _ => panic!("[[{written}]] does not lead to Verori"),
            }
        }
        let twin = index.position(world::note_id("A/Twin.md")).unwrap();
        assert_eq!(index.link_to(twin), "[[A/Twin|Twin]]");
        // Every result's link leads back to it, a book's too.
        for query in [
            "verori", "culture", "room", "twin", "fireball", "wolf", "goblin",
        ] {
            for position in index.search(query).into_iter().take(5) {
                let link = index.link_to(position);
                let target = link.trim_start_matches("[[").trim_end_matches("]]");
                let target = target.split('|').next().unwrap_or(target);
                let (want, heading) = index.target_of(position);
                let key =
                    |heading: Option<String>| heading.map(|words| LinkHeading::of_link(&words));
                match index.resolve_link(target, None) {
                    Go::Item(at, found) => {
                        assert_eq!((at, key(found)), (want, key(heading)), "{link}");
                    }
                    _ => panic!("{link} does not lead to its result"),
                }
            }
        }
    }

    /// The mention rule read the plain way: each target against each source. Too slow for a
    /// campaign (O(targets × sources)); it holds `find_mentions` to the same results.
    fn mentions_by_pairs(index: &ContentIndex) -> HashMap<Uuid, Vec<Mention>> {
        let mut found: HashMap<Uuid, Vec<Mention>> = HashMap::new();
        let sources: Vec<(usize, Vec<String>)> = (0..index.items.len())
            .filter(|&at| index.items[at].mention_end != 0)
            .map(|at| {
                let item = &index.items[at];
                (at, world::links_in(&item.lower_body[..item.mention_end]))
            })
            .collect();
        let sessions =
            (0..index.items.len()).filter(|&at| index.items[at].note_role() == Some(Role::Session));
        for target in index.world.iter().copied().chain(sessions) {
            let item = &index.items[target];
            let keys = item.file_keys();
            let mut names = Vec::new();
            if item.entry.kind == "world" {
                names.push(item.entry.name.to_lowercase());
                names.extend(world::aliases(&item.entry).iter().map(|a| a.to_lowercase()));
            }
            for &(source, ref links) in &sources {
                text_read();
                let from = &index.items[source];
                if source == target
                    || !(links.iter().any(|link| keys.contains(link))
                        || names.iter().any(|name| {
                            names_lower_word(&from.lower_body[..from.mention_end], name)
                        }))
                {
                    continue;
                }
                let mentions = found.entry(item.entry.id).or_default();
                let before = mentions.len();
                mentions.extend(
                    from.lines
                        .iter()
                        .enumerate()
                        .filter(|(_, line)| {
                            line.links_to(&keys) || names.iter().any(|name| line.names(name))
                        })
                        .map(|(line, _)| Mention {
                            source,
                            line: Some(line),
                        }),
                );
                if mentions.len() == before {
                    mentions.push(Mention { source, line: None });
                }
            }
        }
        found
    }

    /// A World entry of kind `world` at `path`, with its lines and `aliases`, as a load makes
    /// one.
    fn world_item(path: &str, name: &str, aliases: &[&str], body: &str) -> Item {
        let mut item = note_item(name, body);
        item.entry = world::note_entry(path, name, body.to_owned());
        item.entry.kind = "world".into();
        let mut fields = serde_yaml_ng::Mapping::new();
        let aliases: Vec<serde_yaml_ng::Value> = aliases.iter().map(|&a| a.into()).collect();
        fields.insert("aliases".into(), aliases.into());
        item.entry.fields = fields.into();
        item.lines = world::lines::lines(body, name, &HashMap::new());
        item
    }

    /// R1: the mention scan reads each text once, whatever the number of names. At the
    /// product bound (20,000 World notes with short bodies) it reads each body and each line of
    /// a body that mentions something once; a scan of each body for each name reads 4×10⁸.
    /// On a generated campaign whose names overlap (`Gate`, `Gatehouse`, `The Gate`), with
    /// aliases, two notes with one name, a second copy of a note (one id), sessions, package
    /// entries and names in other scripts, it finds what the plain rule finds, in its order.
    #[test]
    fn mentions_cost_the_text_and_match_the_plain_rule() {
        const NAMES: [&str; 12] = [
            "Gate",
            "Gatehouse",
            "The Gate",
            "Gate-Gate",
            "Æther Spire",
            "Café Noir",
            "Öl",
            "Здание",
            "Ash",
            "Ashen Keep",
            "keep",
            "x",
        ];
        const WORDS: [&str; 14] = [
            "the",
            "gate",
            "GATE",
            "gatehouse",
            "gates",
            "-",
            "æther",
            "spire",
            "café",
            "noir",
            "öl",
            "здание",
            "ash",
            "keep",
        ];
        let mut seed = Seed(1060);
        let body = |seed: &mut Seed, sessions: usize| {
            let mut text = String::new();
            for _ in 0..1 + seed.next(6) {
                let line = match seed.next(9) {
                    0 => format!("- [[{}]] fell.", seed.pick(&NAMES)),
                    1 => format!("See [[Places/{}#Hall|it]].", seed.pick(&NAMES)),
                    2 => format!("[[{}.md]] and {}.", seed.pick(&NAMES), seed.pick(&NAMES)),
                    3 => format!("```\n{}\n```", seed.pick(&NAMES)),
                    4 => format!("[[Session {}]] went well.", seed.next(sessions.max(1))),
                    5 => format!("| {} | {} |", seed.pick(&NAMES), seed.pick(&WORDS)),
                    _ => (0..2 + seed.next(6))
                        .map(|_| match seed.next(3) {
                            0 => seed.pick(&NAMES),
                            _ => seed.pick(&WORDS),
                        })
                        .collect::<Vec<_>>()
                        .join(if seed.next(2) == 0 { " " } else { "-" }),
                };
                text.push_str(&line);
                text.push_str("\n\n");
            }
            text
        };
        let mut items = Vec::new();
        for (at, name) in NAMES.iter().enumerate() {
            let aliases: &[&str] = match at {
                0 => &["The Old Gate", "Gate"],
                4 => &["Spire"],
                7 => &["Ӂар", ""],
                _ => &[],
            };
            let text = body(&mut seed, 4);
            items.push(world_item(
                &format!("Places/{name}.md"),
                name,
                aliases,
                &text,
            ));
            // Two notes with one name, in two folders.
            let text = body(&mut seed, 4);
            items.push(world_item(&format!("{name}.md"), name, &[], &text));
        }
        // A second copy of a note: one id, two files.
        let mut copy = world_item("Copies/Gate.md", "Gate", &[], &body(&mut seed, 4));
        copy.entry.id = items[0].entry.id;
        items.push(copy);
        for number in 0..4 {
            let name = format!("Session {number}");
            let mut session = note_item(&name, &body(&mut seed, 4));
            session.source = Source::Note(Role::Session, None);
            session.lines = world::lines::lines(&session.entry.body, &name, &HashMap::new());
            items.push(session);
        }
        for number in 0..40 {
            items.push(entry_item(&format!("Entry {number}"), &body(&mut seed, 4)));
        }
        let index = index_of(items);
        let found = index.find_mentions();
        assert_eq!(
            found,
            mentions_by_pairs(&index),
            "the mentions of the plain rule"
        );
        let gate = &found[&index.items[0].entry.id];
        assert!(
            gate.iter().any(|m| m.line.is_none()) && gate.iter().any(|m| m.line.is_some()),
            "the campaign has mentions in lines and in code"
        );

        // A name and a link said many times in one text walk their notes once: 100 notes
        // called Inn, and a session paragraph that says `Inn [[Inn]]` 100 times.
        let mut items: Vec<Item> = (0..100)
            .map(|at| world_item(&format!("Inn {at}/Inn.md"), "Inn", &[], "A room.\n"))
            .collect();
        let mut session = note_item("Session 1", &"Inn [[Inn]] ".repeat(100));
        session.source = Source::Note(Role::Session, None);
        session.lines = world::lines::lines(&session.entry.body, "Session 1", &HashMap::new());
        items.push(session);
        let index = index_of(items);
        TARGETS_VISITED.set(0);
        let found = index.find_mentions();
        let visited = TARGETS_VISITED.get();
        assert_eq!(
            found,
            mentions_by_pairs(&index),
            "the mentions of the plain rule"
        );
        assert_eq!(found.len(), 100, "the paragraph mentions each Inn");
        assert!(
            visited <= 200,
            "a repeated name walks its notes once a text: {visited} visits for one body and one line"
        );

        // The product bound: 20,000 World notes, each naming two others and linking one.
        let count = 20_000;
        let items: Vec<Item> = (0..count)
            .map(|at| {
                let text = format!(
                    "Near Hall {} and Hall {}.\n\nSee [[Hall {}]].\n",
                    seed.next(count),
                    seed.next(count),
                    seed.next(count)
                );
                world_item(&format!("Hall {at}.md"), &format!("Hall {at}"), &[], &text)
            })
            .collect();
        let lines: usize = items.iter().map(|item| item.lines.len()).sum();
        let index = index_of(items);
        TEXTS_READ.set(0);
        let found = index.find_mentions();
        let read = TEXTS_READ.get();
        assert!(found.len() > count / 2, "the notes mention each other");
        assert!(
            count <= read && read <= count + lines,
            "the scan reads each text once: {read} reads for {count} bodies and {lines} lines"
        );
    }
