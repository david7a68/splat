use super::*;

#[test]
fn matches_keep_whole_characters_and_words() {
    let options = |match_case, whole_word| FindOptions {
        match_case,
        whole_word,
    };
    for (text, query, options, found) in [
        ("İ", "i", options(false, false), vec![]),
        (
            "STRAẞE straße",
            "Straße",
            options(false, false),
            vec!["STRAẞE", "straße"],
        ),
        ("aaa", "aa", options(false, false), vec!["aa"]),
        (
            "Ash ash washed",
            "ash",
            options(false, false),
            vec!["Ash", "ash", "ash"],
        ),
        (
            "Ash ash washed",
            "ash",
            options(true, false),
            vec!["ash", "ash"],
        ),
        (
            "Ash ash éash",
            "ash",
            options(false, true),
            vec!["Ash", "ash"],
        ),
        ("Ash", "", options(false, false), vec![]),
        (
            "ghost\u{2011}lit, ghost-lit",
            "ghost-lit",
            options(true, false),
            vec!["ghost\u{2011}lit", "ghost-lit"],
        ),
        (
            "Ghost-lit",
            "ghost\u{2011}lit",
            options(false, true),
            vec!["Ghost-lit"],
        ),
    ] {
        let ranges = match query {
            "" => matches(text, 0..text.len(), query),
            _ => Needle::with_options(query, options).matches(text, 0..text.len()),
        };
        let words: Vec<_> = ranges.into_iter().map(|range| &text[range]).collect();
        assert_eq!(words, found, "{query:?} in {text:?}");
    }
}

fn part(id: &'static str, places: &[usize]) -> Part {
    let found = places
        .iter()
        .map(|at| Match::new(*at, Place::Words(*at..at + 3), *at..at + 3, false));
    Part {
        id: ElementId::Name(id.into()),
        folds: Vec::new(),
        found: Rc::new(Revised::new(found.collect())),
        replace: None,
    }
}

/// Replace is on only while the reader has a text to change. Each time that it comes on, it starts
/// at a match in the text.
#[test]
fn replace_is_on_while_there_is_a_text() {
    let text = |places| Part {
        replace: Some(Replacer {
            editor: EntityId::from(1),
            apply: Rc::new(|_, _, _, _, _| Replaced::Changed),
            edit: Rc::new(|_, _, _| false),
        }),
        ..part("text", places)
    };
    let mut state = State {
        open: true,
        with: Some(String::new()),
        ..State::default()
    };
    state.search("ash".into(), FindOptions::default());
    let values = || part("values", &[0, 9]);
    for (drawing, editable, current) in [
        (vec![values(), part("rules", &[4])], false, Some(0)),
        // The values are out from the next frame on.
        (vec![values(), text(&[4, 40])], true, None),
        (vec![text(&[4, 40])], true, Some(0)),
        (vec![values()], false, Some(0)),
        (vec![values(), text(&[])], true, None),
        (vec![text(&[])], true, None),
    ] {
        state.drawing = drawing;
        state.count(editable);
        assert_eq!((state.replaces(), state.current), (editable, current));
    }
}

/// The current match is the same words when the matches around it change.
#[test]
fn the_current_match_is_kept_by_what_it_is() {
    let mut state = State {
        open: true,
        ..State::default()
    };
    state.search("ash".into(), FindOptions::default());
    let held_after = |from| {
        Some(Held {
            part: Owner::Part(ElementId::Name("note".into())),
            from,
            number: 0,
            moved: true,
        })
    };
    for (held, drawing, current) in [
        (None, [&[0, 9][..], &[4, 40, 70]], Some(0)),
        (held_after(40), [&[0, 9], &[4, 40, 70]], Some(3)),
        // A match before it appears, and then the match itself goes.
        (None, [&[0, 9], &[4, 20, 40, 70]], Some(4)),
        (None, [&[0, 9], &[4, 20, 70]], Some(4)),
        (None, [&[0, 9], &[4, 20]], Some(3)),
        // After the last match only the DM starts over.
        (held_after(23), [&[0, 9], &[4, 20]], None),
        (None, [&[0], &[4, 20]], None),
    ] {
        state.held = held.or(state.held.take());
        state.drawing = vec![part("other", drawing[0]), part("note", drawing[1])];
        state.count(false);
        assert_eq!(state.current, current, "{drawing:?}");
    }
    let reversed = vec![part("note", &[4]), part("other", &[0, 9])];
    state.held = held_after(7);
    state.drawing = reversed;
    state.count(false);
    assert_eq!(state.current, Some(1), "the next document");
    // Two matches in one drawn row of fields have the place of the row. The number tells them apart
    // while the parts stay. With another part, it is the first one of the row.
    let row = || part("note", &[4, 4, 20]);
    (state.current, state.held) = (Some(1), None);
    let other = || part("other", &[0, 9]);
    for (drawing, current) in [
        (vec![row()], 1),
        (vec![row()], 1),
        (vec![other(), row()], 2),
    ] {
        state.drawing = drawing;
        state.count(false);
        assert_eq!(state.current, Some(current), "a match in the row");
    }
    // A number that the page gives is for the text that comes, also when the same parts are there.
    let note = || part("note", &[4, 20, 40]);
    state.drawing = vec![other(), note()];
    state.count(false);
    (state.current, state.held) = (Some(2), None);
    state.drawing = vec![part("other", &[0]), note()];
    state.count(false);
    assert_eq!(state.current, Some(2), "the number of the page");
}
