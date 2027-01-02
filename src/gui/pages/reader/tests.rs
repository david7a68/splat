//! The Markdown view, drawn in place of the page (`State::preview`).
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::Preview;
use crate::content::dice_text::{D20, RollLink};
use crate::fixtures::Seed;
use crate::gui::harness::MouseInput::{Down, Move, Up};
use crate::gui::harness::{Query, Shell};
use crate::gui::kit::markdown::{CHECK_EVERY_ROW, FOCUSED, FULL_SIZE, LAST_PLACED, ROLL_RESULT};
use crate::gui::kit::{self, link_card::WAIT};
use crate::gui::theme::{L, MIN_TARGET, S, Type, TypeFace, XXL, colors};
use gpui::{IntoElement, ParentElement, ScrollDelta, ScrollHandle, Styled, div, point, px};
use gpui::{Modifiers, Pixels, Point};
use splat::content::art::{ART_FILE, ArtIndex};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const MAP: &str = "*The keep* ([image](https://a/map.png))";
const TRAIL: &str = "Words on a line.\n\n";
const MEASURE: f32 = crate::design::tokens::READER_MEASURE;

fn indexed(name: &str, seed: Seed) -> Shell {
    let mut shell = Shell::new(name, seed);
    shell.expect_index();
    shell
}

/// Show `part` in place of the page in a scroll column `width` wide; the column's handle.
fn show_scrolled(
    shell: &mut Shell,
    width: f32,
    part: impl Fn(&ScrollHandle) -> gpui::AnyElement + 'static,
) -> ScrollHandle {
    use gpui::{InteractiveElement, StatefulInteractiveElement};
    let scroll = ScrollHandle::new();
    let column = scroll.clone();
    let height = shell.size().height - px(120.);
    let preview: Preview = Rc::new(move |_, _, _| {
        let reader = div().id("reader-column").w(px(width) + S).h(height);
        // The room of a scroll column before the text edge.
        let reader = reader.ml(-S).pl(S);
        let reader = reader.overflow_y_scroll().track_scroll(&column);
        let (before, after) = kit::scroll::takes_asks(&column, gpui::Axis::Vertical);
        let page = kit::v_flex().size_full().bg(colors().page).p(L);
        page.child(kit::Button::secondary("before", "Before"))
            .child(before)
            .child(reader.child(part(&column)))
            .child(after)
            .child(kit::Button::secondary("after", "After"))
            .into_any_element()
    });
    shell.show_preview(preview);
    scroll
}

type Words = Rc<RefCell<String>>;

/// A note whose words the test can change, as an editor or a sync does.
fn show_words(
    shell: &mut Shell,
    id: &'static str,
    width: f32,
    words: String,
) -> (Words, ScrollHandle) {
    let words = Rc::new(RefCell::new(words));
    let shown = words.clone();
    let scroll = show_scrolled(shell, width, move |column| {
        let note = kit::markdown(id, shown.borrow().clone());
        note.entry("The keep").jump_in(column).into_any_element()
    });
    (words, scroll)
}

fn rewrite(shell: &mut Shell, words: &Words, from: &str, to: &str) {
    let next = words.borrow().replace(from, to);
    assert_ne!(*words.borrow(), next, "{from}");
    *words.borrow_mut() = next;
    shell.update(|_, _, cx| cx.notify());
}

pub(crate) fn copy(shell: &mut Shell) -> String {
    let unchanged = gpui::ClipboardItem::new_string("unchanged".into());
    shell.update(|_, _, cx| cx.write_to_clipboard(unchanged));
    shell.press("ctrl-c");
    shell.clipboard_text().unwrap()
}

/// Rest the pointer at `at` (no button held), and settle.
pub(crate) fn rest_pointer(shell: &mut Shell, at: Point<Pixels>) {
    let event = crate::gui::harness::pointer::hover(at);
    shell.update(move |_, window, cx| {
        window.dispatch_event(event, cx);
    });
}

fn line(shell: &mut Shell, words: &str) -> gpui::Bounds<Pixels> {
    let found = shell.text_bounds(|text| text == words);
    found.unwrap_or_else(|| panic!("no {words} in {:?}", shell.texts()))
}

fn wheel(shell: &mut Shell, at: Point<Pixels>, lines: f32) {
    let by = ScrollDelta::Lines(point(0., lines));
    shell.scroll(at, by, Modifiers::default());
    shell.settle();
}

fn scroll_part(shell: &mut Shell, scroll: &ScrollHandle, part: f32) {
    scroll.set_offset(point(px(0.), -scroll.max_offset().y * part));
    shell.settle();
}

/// The link that has the keyboard and its ring.
fn ring() -> Option<String> {
    let name = kit::probe::unique_name(|name| name.starts_with(FOCUSED))?;
    Some(name[FOCUSED.len()..].to_owned())
}

pub(crate) fn tab_to(shell: &mut Shell, name: &str) {
    for _ in 0..80 {
        if ring().as_deref() == Some(name) {
            return;
        }
        shell.press("tab");
    }
    panic!("Tab never reached {name}: {:?}", kit::probe::names());
}

/// The result under a roll table.
fn result() -> Option<String> {
    let result = format!("{ROLL_RESULT}: ");
    kit::probe::unique_name(|name| name.starts_with(&result))
}

/// The note that Lookup reads.
fn reads(shell: &mut Shell) -> Option<String> {
    shell.read(|root| {
        let id = crate::gui::pages::lookup::reading(root)?;
        let index = root.app.lookup.index()?;
        Some(index.items[index.position(id)?].entry.name.clone())
    })
}

/// A package folder with pictures for links. Keep it while the reader uses them.
struct Art(tempfile::TempDir);

impl Art {
    fn new(width: u32, height: u32) -> Self {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("Figures")).unwrap();
        let picture = image::DynamicImage::new_rgb8(width, height);
        for name in ["map", "plan"] {
            let file = root.path().join(format!("Figures/{name}.png"));
            picture.save(file).unwrap();
        }
        Self(root)
    }

    fn draws(&self, shell: &mut Shell, names: &[&str]) {
        let link = |name: &&str| format!("\"https://a/{name}.png\":\"Figures/{name}.png\"");
        let links = names.iter().map(link).collect::<Vec<_>>().join(",");
        let text = format!("```json\n{{\"splat_art\":1,\"links\":{{{links}}}}}\n```\n");
        std::fs::write(self.0.path().join(ART_FILE), text).unwrap();
        let index = Arc::new(ArtIndex::load([self.0.path()]));
        shell.update_and_notify(|root| crate::art::use_index(&root.ctx, index));
    }
}

#[test]
fn copy_from_one_reader() {
    let edges = |shell: &mut Shell, name: &str| {
        let picture = shell.capture_pixels(name);
        let selected = kit::probe::find_all("Selected words");
        let edge = |span: gpui::Bounds<Pixels>| {
            [span.left(), span.right() - px(1.)].map(|x| {
                let strip = gpui::Bounds::new(
                    point(x - px(1.), span.top()),
                    gpui::size(px(3.), span.size.height),
                );
                shell.paints(&picture, strip, colors().accent_fill)
            })
        };
        selected.into_iter().map(edge).collect::<Vec<_>>()
    };
    let start = |row: gpui::Bounds<Pixels>| point(row.left() + px(0.5), row.center().y);
    let after = |row: gpui::Bounds<Pixels>| point(row.right() - px(1.), row.center().y);
    let mut shell = Shell::new("reader-copy", Seed::Empty);
    let source = "## North\n\nA **wide** [river](https://example.org) winds past the mill.\n\n<!-- secret -->\n\n- Raven\n\n> End";
    let state = Rc::new(RefCell::new((source.to_owned(), "First entry", 360.)));
    let shown = state.clone();
    show_scrolled(&mut shell, 760., move |_| {
        let (words, owner, width) = shown.borrow().clone();
        let left = kit::markdown("left", words).entry(owner);
        let right = kit::markdown("right", "Other\n\nBeside\n\nAcross\n\nElsewhere");
        let row = kit::flex_row().gap(L).child(div().w(px(width)).child(left));
        row.child(div().w(px(260.)).child(right)).into_any_element()
    });
    let first = line(&mut shell, "North");
    let last = line(&mut shell, "End");
    let other = line(&mut shell, "Other");
    let beside = line(&mut shell, "Beside");
    let next = line(&mut shell, "Across");
    shell.drag(after(other), start(beside));
    assert_eq!(copy(&mut shell), "\n");
    shell.expect_no_target("Selected words", "only a paragraph break");
    shell.drag(start(other), after(beside));
    assert_eq!(copy(&mut shell), "Other\nBeside");
    assert_eq!(
        edges(&mut shell, "reader-copy__join__1200x800"),
        [[true, false], [false, true]],
        "no lines at the join"
    );
    shell.drag(after(other), start(next));
    assert_eq!(copy(&mut shell), "\nBeside\n");
    let middle = edges(&mut shell, "reader-copy__between__1200x800");
    let from = point(first.left() + px(0.5), first.center().y);
    let to = point(last.left() + px(180.), last.center().y);
    let expected = "North\nA wide river winds past the mill.\nRaven\nEnd";
    shell.drag(to, from);
    assert_eq!(copy(&mut shell), expected, "from the end back");
    let across = point(line(&mut shell, "Other").center().x, to.y);
    let drag = [(Down, from), (Move, across), (Up, across)]
        .map(|(what, at)| what.event(at, Modifiers::default(), gpui::MouseButton::Left));
    shell.pointer_batch(drag.to_vec());
    assert_eq!(
        copy(&mut shell),
        expected,
        "the reader beside it adds nothing"
    );
    let change = |shell: &mut Shell, words: &str, owner, width| {
        *state.borrow_mut() = (words.to_owned(), owner, width);
        shell.update(|_, _, cx| cx.notify());
    };
    change(&mut shell, source, "First entry", 140.);
    assert_eq!(
        copy(&mut shell),
        expected,
        "a narrower column keeps the selection"
    );
    change(&mut shell, source, "Second entry", 360.);
    assert_eq!(
        copy(&mut shell),
        "unchanged",
        "the selection was the other entry's"
    );
    shell.drag(from, to);
    change(
        &mut shell,
        "## North\n\nReplacement words.",
        "Second entry",
        360.,
    );
    assert_eq!(copy(&mut shell), "unchanged", "the words changed");
    // The selected words are a search of Lookup: their first line.
    let last = line(&mut shell, "Replacement words.");
    shell.drag(from, last.center());
    shell.press("ctrl-shift-k");
    assert_eq!(shell.lookup_query(), "North");

    // Rows that were never drawn are copied too, with their headings and the links' words.
    use super::entry::{EntryView, Source};
    let mut shell = Shell::new("reader-selection", Seed::Empty);
    let room =
        |n| format!("## Room {n}\n\nOn the way to [the ford {n}](https://example.com/ford).\n\n");
    let body: String = (0..180).map(room).collect();
    let words = crate::design::memo::Revised::new(()).revision();
    let scroll = show_scrolled(&mut shell, MEASURE, move |column| {
        let links = Arc::new(crate::library::view::NoLinks);
        EntryView::of_words(
            "rooms",
            words,
            ("Rooms", None, &body),
            Source::default(),
            links,
        )
        .jump_in(column)
        .into_any_element()
    });
    let first = line(&mut shell, "Room 0");
    shell.hold_and_move(point(first.left(), first.center().y), first.center());
    scroll_part(&mut shell, &scroll, 1.);
    let last = line(&mut shell, "Room 179");
    shell.release(point(last.left(), last.center().y));
    let room = |n| format!("Room {n}\nOn the way to the ford {n}.\n");
    assert_eq!(copy(&mut shell), (0..179).map(room).collect::<String>());
    let mut scrolled = edges(&mut shell, "reader-copy__scrolled__1200x800");
    assert!(scrolled.len() > 1);
    let last = scrolled.pop().unwrap();
    assert!(scrolled.iter().all(|row| *row == [false, false]));

    // A selected missing link keeps its own ink even on the current match.
    let find = kit::FindHandle::default();
    let reader = find.clone();
    show_scrolled(&mut shell, MEASURE, move |_| {
        kit::markdown(
            "gate",
            "Take the [brass key](splat-missing:Vault) and the ==silver key==.",
        )
        .find(&reader)
        .into_any_element()
    });
    assert!(shell.finds(&find, "key"));
    let words = "Take the brass key and the ==silver key==.";
    let row = line(&mut shell, words);
    let at = |x| point(x, row.center().y);
    shell.drag(at(row.left() + px(0.5)), at(row.right() + px(8.)));
    assert_eq!(copy(&mut shell), words);
    let picture = shell.capture_pixels("reader-copy__selected-match__1200x800");
    let mark = shell.current_match().expect("the key in the missing link");
    let c = colors();
    assert!(shell.paints(&picture, mark, c.found.blend(c.selection)));
    let span = shell.expect_bounds("Selected words", "the selected line");
    for x in [span.left(), span.right() - px(1.)] {
        assert!(
            shell.has_ink(&picture, point(x, span.center().y), c.accent_fill),
            "both ends of the selected line have an edge"
        );
    }
    assert!(
        shell.paints(&picture, mark, c.muted),
        "the missing link keeps its ink"
    );
    assert!(
        shell.paints(&picture, row, c.faint),
        "the == signs keep their ink"
    );
    assert!(shell.has_ink(
        &picture,
        point(mark.center().x, mark.top()),
        c.result.warning.blend(c.selection),
    ));

    // The folded body has no selected words. An empty table cell still has its separator.
    let source = "## Gate\n\nHidden\n\n## Hall\n\nDoor\n\n| From | Via | To |\n|---|---|---|\n| North | | Ford |\n| | South | West |";
    let note = splat_content_ui::note_draft::NoteBody::new(source).snapshot();
    let hidden = note.folds.update(|folds| {
        folds.follow(&note);
        assert!(folds.fold(&note, 0));
        kit::markdown::hidden_sections(folds, &(0..source.len()), None)
    });
    let folds = kit::markdown::HeadingFolds::reader(note, hidden);
    show_scrolled(&mut shell, MEASURE, move |_| {
        kit::markdown("folded", source)
            .heading_folds(folds.clone())
            .into_any_element()
    });
    assert!(!shell.shows_text("Hidden"));
    let gate = after(line(&mut shell, "Gate"));
    let door = start(line(&mut shell, "Door"));
    shell.hold_and_move(door, gate);
    let folded = edges(&mut shell, "reader-copy__folded__1200x800");
    shell.release(gate);
    assert_eq!(copy(&mut shell), "\nHall\n");
    let north = after(line(&mut shell, "North"));
    let south = start(line(&mut shell, "South"));
    shell.drag(north, south);
    assert_eq!(copy(&mut shell), "\t\tFord\n\t");
    let cells = edges(&mut shell, "reader-copy__cells__1200x800");
    assert_eq!(middle, [[true, true]], "mark both ends of Beside");
    assert_eq!(folded, [[true, true]], "dragging back across a folded body");
    assert_eq!(cells, [[true, true]], "skip empty cells at both ends");
    assert_eq!(last, [false, true], "the real start is above the view");
}

#[test]
fn a_note_link_opens_its_note_in_lookup() {
    let mut shell = indexed("markdown-links", Seed::World);
    show_scrolled(&mut shell, MEASURE, |column| {
        let note = "[[Verori|The home country]] lies past the river.\n\n**Oaken Gate** stands by [[Verori|the home road]].";
        kit::markdown("setting", note)
            .compact()
            .jump_in(column)
            .into_any_element()
    });
    let link = shell.expect_bounds("The home country", "the link's target");
    assert!(link.size.height >= MIN_TARGET);
    tab_to(&mut shell, "The home country");
    shell.press("enter");
    assert_eq!(reads(&mut shell).as_deref(), Some("Verori"));
    shell.press("escape");
    // A press held while a new index lands opens its own note, also when a link appears before it.
    let gate = shell.campaign().path.join("Oaken Gate.md");
    std::fs::write(gate, crate::library::note_text("Oaken Gate", "rule", None)).unwrap();
    shell.expect_no_target("Oaken Gate", "a bold name, not a link");
    let road = shell
        .expect_bounds("the home road", "the second link")
        .center();
    shell.mouse(Down, road, Modifiers::default());
    shell.new_index_in_one_frame();
    shell.expect_bounds("Oaken Gate", "the new index makes the name a link");
    assert_eq!(
        shell.bounds("The home country"),
        Some(link),
        "no frame without its target"
    );
    shell.settle();
    shell.mouse(Up, road, Modifiers::default());
    assert_eq!(reads(&mut shell).as_deref(), Some("Verori"));
    shell.press("escape");
    // A note link beside a dice link: 1 px inside each, only that one acts.
    let dice = RollLink::d20(D20::Check, 6, "Strength");
    let pair = format!("Go [[Verori|A]]{} now.", dice.markdown("...more"));
    show_words(&mut shell, "pair", MEASURE, pair);
    let note = shell.expect_bounds("A", "the note link");
    let roll = shell.expect_bounds("...more", "the dice link");
    let in_note = point(note.right() - px(1.), note.center().y);
    let in_roll = point(roll.left() + px(1.), roll.center().y);
    for (at, opens) in [(in_note, true), (in_roll, false)] {
        let asks = crate::rolls::ASKS.get();
        shell.click_at(at);
        let rolled = crate::rolls::ASKS.get() > asks;
        assert_eq!((shell.lookup_open(), rolled), (opens, !opens));
        shell.press("escape");
    }
    // The first letter of a wrapped link's next line is part of the link.
    show_words(
        &mut shell,
        "narrow",
        150.,
        "Go [[Verori|homeland]] or [[Verori|Verori]] now.".into(),
    );
    let words = shell.text_bounds(|words| words.starts_with("Go")).unwrap();
    let second = shell.expect_bounds("Verori", "the second link");
    assert!(second.top() > shell.expect_bounds("homeland", "the first link").top());
    shell.click_at(point(words.left() + px(1.), second.center().y));
    assert!(shell.lookup_open());
}

/// The note editor puts its field in a hole of the written note, and opens at the pressed byte.
#[test]
fn a_press_and_a_hole_keep_the_source_places() {
    const SOURCE: &str = "[Some linked words](https://example.test)\n\n> Quoted words\n\n- [ ] Climb\n- Rope\n\n| Wing | Count |\n| --- | --- |\n| Feathers | Two |\n\nLast words.";
    let mut shell = indexed("markdown-hole", Seed::Empty);
    let hole = Rc::new(RefCell::new(None));
    let start = Rc::new(Cell::new(0));
    let pressed = Rc::new(RefCell::new(Vec::new()));
    let tasks = Rc::new(Cell::new(None));
    let (cut, from, words, task) = (hole.clone(), start.clone(), pressed.clone(), tasks.clone());
    show_scrolled(&mut shell, MEASURE, move |_| {
        let (words, task) = (words.clone(), task.clone());
        let mut note = kit::markdown("hole", SOURCE)
            .start(from.get())
            .on_task_press(move |act, _, _| task.set(Some(act.at)))
            .on_press_source(move |at, _, _, _| words.borrow_mut().extend(at));
        if let Some(range) = cut.borrow().clone() {
            note = note.hole(
                range,
                kit::text(Type::Prose, colors().text, "The editor"),
                false,
            );
        }
        note.into_any_element()
    });
    let left = line(&mut shell, "Last words.").left();
    for (words, x, byte) in [
        ("Last words.", 1., "Last"),
        ("Last words.", 400., ""),
        ("Rope", -8., "Rope"),
        ("Feathers", 4., "| Feathers"),
    ] {
        let at = line(&mut shell, words);
        shell.click_at(point(at.left() + px(x), at.center().y));
        let byte = SOURCE.find(byte).filter(|_| !byte.is_empty());
        assert_eq!(
            pressed.borrow_mut().pop(),
            byte.or(Some(SOURCE.len())),
            "{words} {x}"
        );
    }
    let open = shell.expect_bounds("Open task: Climb", "the task's box");
    assert!(open.size.width >= MIN_TARGET && open.size.height >= MIN_TARGET);
    shell.click("Open task: Climb");
    assert_eq!(
        (tasks.get(), pressed.borrow().len()),
        (SOURCE.find("[ ]"), 0)
    );
    let quote = SOURCE.find('>').unwrap();
    let list = SOURCE.find('-').unwrap();
    for (range, gone, inset) in [
        (0..quote - 2, Some("Some linked words"), false),
        (quote..list, Some("Quoted words"), true),
        (SOURCE.len()..SOURCE.len(), None, false),
    ] {
        *hole.borrow_mut() = Some(range);
        shell.update(|_, _, cx| cx.notify());
        for words in ["Some linked words", "Quoted words", "Last words."] {
            assert_eq!(shell.shows_text(words), gone != Some(words), "{words}");
        }
        let editor = line(&mut shell, "The editor");
        assert_eq!(
            editor.left() > left,
            inset,
            "a hole in a quote keeps its inset"
        );
        shell.click_at(editor.center());
        assert!(
            pressed.borrow().is_empty(),
            "a press in the hole is the editor's"
        );
    }
    // A start inside the note draws the rest, at the same places.
    start.set(SOURCE.find("Last").unwrap());
    shell.update(|_, _, cx| cx.notify());
    assert!(shell.shows_text("Last words.") && !shell.shows_text("Quoted words"));

    // A written note keeps the height of each source line, so the editor's text does not move.
    const WRITTEN: &str = "\n# A title\n\n  \nFirst line\nsecond [linked words](https://example.test)\n- One bird\n- Two birds\n\n## A section\n<!-- one\ntwo -->\n\n---\nThe last line.\n";
    show_scrolled(&mut shell, MEASURE, move |_| {
        kit::markdown("written", WRITTEN)
            .written()
            .into_any_element()
    });
    let row = Type::Prose.line_px();
    let title = line(&mut shell, "A title").top();
    let first = title + Type::Display.line_px() + S + row * 2.;
    let section = first + row * 4. + XXL;
    let comment = section + Type::Title.line_px() + S;
    for (words, y) in [
        ("First line\nsecond linked words", first),
        ("Two birds", first + row * 3.),
        ("A section", section),
        ("⋯", comment),
        ("The last line.", comment + row * 3.),
    ] {
        assert_eq!(line(&mut shell, words).top(), y, "{words:?}");
    }
}

/// A held press acts only on the control where it began, while the words stay the same.
#[test]
fn a_held_press_ends_on_its_own_control() {
    const TASK: &str = "Open task: Shut the gate";
    let mut shell = indexed("markdown-task-press", Seed::Empty);
    let art = Art::new(40, 20);
    let above = format!("{MAP}\n\n");
    let source = format!(
        "{above}- [ ] Shut the gate\n\nFollow [Map](https://example.org/map) today.\n\nEnd."
    );
    let source = Rc::new(RefCell::new(source));
    let acts = Rc::new(Cell::new((0, 0)));
    let (shown, on_task, on_link) = (source.clone(), acts.clone(), acts.clone());
    show_scrolled(&mut shell, MEASURE, move |column| {
        let (on_task, on_link) = (on_task.clone(), on_link.clone());
        kit::markdown("held-controls", shown.borrow().clone())
            .start(above.len())
            .on_task_press(move |_, _, _| on_task.set((on_task.get().0 + 1, on_task.get().1)))
            .on_target(move |_, _, _| on_link.set((on_link.get().0, on_link.get().1 + 1)))
            .jump_in(column)
            .into_any_element()
    });
    for (name, other, act) in [(TASK, "Map", (1, 0)), ("Map", TASK, (0, 1))] {
        for case in [
            "new art",
            "new words",
            "the other control",
            "a key",
            "held long",
        ] {
            art.draws(&mut shell, &[]);
            let at = shell.expect_bounds(name, name).center();
            acts.set((0, 0));
            shell.mouse(Down, at, Modifiers::default());
            let mut release = at;
            match case {
                "new words" => rewrite(&mut shell, &source, "End.", "End. End."),
                "new art" => art.draws(&mut shell, &["map"]),
                "held long" => shell.wait(Duration::from_millis(1500)),
                "a key" => shell.press("escape"),
                _ => release = shell.expect_bounds(other, other).center(),
            }
            shell.mouse(Up, release, Modifiers::default());
            let wanted = matches!(case, "held long" | "new art").then_some(act);
            assert_eq!(
                acts.get(),
                wanted.unwrap_or_default(),
                "{name} held, {case}"
            );
        }
        // The whole app has one distance for a drag.
        for (x, wanted) in [(4., act), (5., (0, 0))] {
            let at = shell.expect_bounds(name, name).center() - point(px(2.), px(0.));
            acts.set((0, 0));
            shell.mouse(Down, at, Modifiers::default());
            shell.mouse(Up, at + point(px(x), px(0.)), Modifiers::default());
            assert_eq!(acts.get(), wanted, "{name} moved {x} px");
        }
    }
}

#[test]
fn a_figure_opens_full_size() {
    let mut shell = Shell::sized("markdown-figures", Seed::Empty, 960., 640.);
    let art = Art::new(3200, 1600);
    art.draws(&mut shell, &["map"]);
    let dice = RollLink::d20(D20::Check, 6, "Strength").markdown("+6");
    let first = format!("{MAP}\n\n{dice} to lift the gate.\n");
    let (words, _) = show_words(&mut shell, "keep", MEASURE, first);
    let picture = |shell: &mut Shell| shell.expect_bounds(FULL_SIZE, "the viewer is open");
    shell.click("The keep");
    let fit = picture(&mut shell);
    shell.expect_words("Wheel to zoom");
    shell.click("Zoom out");
    wheel(&mut shell, fit.center(), -1.);
    assert_eq!(
        picture(&mut shell),
        fit,
        "the fitted picture is the smallest"
    );
    shell.click("100%");
    let actual = picture(&mut shell);
    assert_eq!(actual.size.width, px(3200.));
    shell.capture("reader-map__actual__960x640");
    shell.press("right");
    let right = picture(&mut shell);
    assert!(right.left() < actual.left());
    let by = point(px(60.), px(70.));
    shell.drag(fit.center(), fit.center() + by);
    assert_eq!(picture(&mut shell).origin, right.origin + by);
    shell.press("= = = = = = = = = = = =");
    wheel(&mut shell, fit.center(), 1.);
    assert_eq!(
        picture(&mut shell).size.width,
        px(25600.),
        "zoom stops at 800%"
    );
    // Escape gives the keyboard back to the figure. No key acts under the viewer.
    shell.press("escape");
    shell.expect_no_target(FULL_SIZE, "Escape closes it");
    shell.press("enter");
    assert_eq!(picture(&mut shell), fit);
    shell.press("ctrl-k ctrl-j");
    assert!(!shell.lookup_open() && !shell.notes_open());
    shell.press("tab tab shift-tab shift-tab enter");
    shell.expect_no_target(FULL_SIZE, "Close kept the keyboard");
    assert!(
        shell.read_app(|app| app.number_preview().is_none()),
        "no roll under the viewer"
    );
    shell.press("enter");
    picture(&mut shell);
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    shell.expect_no_target(FULL_SIZE, "the viewer goes when the keyboard goes under it");
    shell.click("The keep");
    rewrite(&mut shell, &words, MAP, "The keep burned down.");
    shell.expect_no_target(FULL_SIZE, "the note has no picture now");
    assert!(shell.shows_text("The keep burned down."));
    // The button of a small picture has room for a press, and the picture keeps its size.
    let small = Art::new(16, 32);
    small.draws(&mut shell, &["map"]);
    rewrite(&mut shell, &words, "The keep burned down.", MAP);
    shell.capture("reader-map__small__960x640");
    let button = shell.expect_bounds("The keep", "the picture's button");
    assert_eq!(button.size, gpui::size(MIN_TARGET, px(32.)));
}

/// Drag at the visible foot, before the bottom of the table comes into view.
pub(crate) fn drag_table(shell: &mut Shell, column: &ScrollHandle, last: &str) {
    use crate::gui::theme::SCROLL_BAR_WIDTH;
    shell.settle();
    let bottom = column.bounds().bottom();
    let offset = column.offset();
    let columns = shell.expect_bounds("Table columns", "the moving half of the table");
    assert!(columns.top() < bottom - MIN_TARGET && columns.bottom() > bottom);
    assert!(!shell.shows_text(last), "{last} already in view");
    let y = bottom - SCROLL_BAR_WIDTH / 2.;
    shell.drag(point(columns.left() + S, y), point(columns.right(), y));
    shell.settle();
    shell.expect_words(last);
    assert_eq!(column.offset(), offset, "dragging the bar keeps the row");
    let (_, clip) = kit::probe::find_in_view("Table columns").unwrap();
    assert!(clip.bottom() <= bottom - SCROLL_BAR_WIDTH);
}

#[test]
fn reader_tables() {
    const TABLE: &str = "| [Level](https://example.org/level) | Proficiency Bonus | Features | Cantrips | Prepared Spells | 1st | 2nd | 3rd | 4th | 5th | 6th | 7th | 8th | 9th |\n\
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n";
    const ROW: &str =
        "| 5 | +3 | Memorize Spell | 4 | 9 | 4 | 3 | 2 | 0 | 0 | 0 | 0 | 0 | Ninth-slot |\n";
    let shift_wheel = |shell: &mut Shell, at, lines| {
        shell.scroll(at, ScrollDelta::Lines(point(lines, 0.)), Modifiers::shift());
        shell.settle();
    };
    for (window, width, scrolls) in [((1920., 1080.), 1100., false), ((960., 640.), 380., true)] {
        let mut shell = Shell::sized("reader-tables", Seed::Empty, window.0, window.1);
        let find = kit::FindHandle::default();
        let presses = Rc::new(Cell::new(0));
        let (reader, on_link) = (find.clone(), presses.clone());
        let column = show_scrolled(&mut shell, width, move |column| {
            let on_link = on_link.clone();
            let below = "More words below.\n\n".repeat(60);
            kit::Markdown::new(
                "table",
                format!("{TABLE}{}\nThe end.\n\n{below}", ROW.repeat(60)),
            )
            .jump_in(column)
            .on_target(move |_, _, _| on_link.set(on_link.get() + 1))
            .find(&reader)
            .wide_tables()
            .into_any_element()
        });
        let hint = "More columns: scroll sideways or use Shift+wheel.";
        assert_eq!(shell.has_target(hint), scrolls);
        shell.capture(&format!(
            "reader-tables__01-wide-table__{}x{}",
            window.0, window.1
        ));
        shell.click(Query::link("Level"));
        tab_to(&mut shell, "Level");
        shell.press("enter");
        assert_eq!(presses.get(), 2, "a cell's link takes a press and Enter");
        if !scrolls {
            continue;
        }
        let fixed = line(&mut shell, "Level");
        drag_table(&mut shell, &column, "9th");
        assert_eq!(line(&mut shell, "Level"), fixed);
        let bottom = column.bounds().bottom() - crate::gui::theme::SCROLL_BAR_WIDTH;
        for cell in ["5", "Ninth-slot"] {
            let last = shell
                .texts()
                .into_iter()
                .filter(|(text, _)| text == cell)
                .map(|(_, at)| at.bottom())
                .max()
                .unwrap();
            assert!(
                last <= bottom && last > bottom - px(60.),
                "{cell}: {last:?}"
            );
        }
        // The wheel moves the note and the headings stay. Shift+wheel moves the table only.
        let at = column.bounds().center();
        shift_wheel(&mut shell, at, 1000.);
        wheel(&mut shell, at, -6.);
        let down = column.offset().y;
        let level = line(&mut shell, "Level");
        assert!(down < px(-100.) && (level.top() - column.bounds().top()).abs() < px(6.));
        assert_eq!(line(&mut shell, "Features").top(), level.top());
        let before = line(&mut shell, "Features").left();
        shift_wheel(&mut shell, at, -1.);
        assert!(line(&mut shell, "Features").left() < before);
        shift_wheel(&mut shell, at, -1000.);
        shift_wheel(&mut shell, at, -1.);
        assert!(shell.shows_text("9th"));
        assert_eq!(column.offset().y, down);
        shift_wheel(&mut shell, at, 1000.);
        shell.in_window(|window, cx| find.excerpt("Ninth", 1, window, cx));
        shell.settle();
        assert!(shell.shows_text("Ninth-slot"), "Find shows the late column");
        wheel(&mut shell, at, -1000.);
        assert!(
            !shell.shows_text("Level"),
            "the headings end with the table"
        );
    }
    // Tab reaches the reading area, then the strip of columns.
    let mut shell = Shell::small("reader-table-keys", Seed::Empty);
    let scroll = ScrollHandle::new();
    let column = scroll.clone();
    shell.show_preview(Rc::new(move |_, _, _| {
        let note = format!("{TABLE}{ROW}\nThe end.\n\n{}", TRAIL.repeat(60));
        let pane = kit::Pane::new("keyboard-reader")
            .header(kit::Button::secondary("before-table", "Read note"))
            .scroll(&column)
            .child(
                kit::Markdown::new(
                    "table-keys",
                    note.replace("[Level](https://example.org/level)", "Level"),
                )
                .wide_tables(),
            );
        div().h_full().w(px(380.)).child(pane).into_any_element()
    }));
    shell.click("Read note");
    shell.press("tab end");
    assert_eq!(-scroll.offset().y, scroll.max_offset().y);
    shell.press("home");
    let before = line(&mut shell, "Features").left();
    shell.press("tab right");
    assert!(line(&mut shell, "Features").left() < before);
    shell.press("end");
    assert!(shell.shows_text("9th") && scroll.offset().y == px(0.));
    shell.press("home");
    let (first, end) = (line(&mut shell, "Level"), line(&mut shell, "The end."));
    shell.drag(
        point(first.left(), first.center().y),
        point(end.left(), end.center().y),
    );
    let copied = copy(&mut shell);
    assert!(copied.starts_with("Level\tProficiency Bonus\t") && copied.ends_with("\tNinth-slot\n"));
    // The DM can explicitly ask for a random level.
    let levels = "| Level | Gift |\n|---|---|\n| 1–2 | A net |\n| 3–4 | A bell |\n";
    let marked = format!("<!-- splat:rolls key=gifts dice=1d4 -->\n\n{levels}");
    show_words(&mut shell, "level-roll", MEASURE, marked);
    shell.expect_unclipped("Roll 1d4");
    shell.expect_unclipped("Your roll for Gifts");
}

/// A jump goes to its heading, also far away and before a picture above it has its size. The
/// DM's own scroll ends it.
#[test]
fn a_typed_jump_scrolls_to_its_heading() {
    let note = uuid::Uuid::from_u128(0x982);
    let pane = Rc::new(RefCell::new(
        kit::markdown::PaneJump::<uuid::Uuid>::default(),
    ));
    let mut shell = indexed("markdown-links", Seed::Empty);
    let art = Art::new(300, 160);
    art.draws(&mut shell, &["map"]);
    let far = TRAIL.repeat(200);
    let top = |shell: &mut Shell, scroll: &ScrollHandle| {
        let heading = shell.text_bounds(|text| text == "Later that night")?;
        Some(heading.top() - scroll.bounds().top())
    };
    for (id, body, asked, dm_scrolls) in [
        (
            "far",
            format!("{far}## Later that night\n\n{far}"),
            "Later\u{a0}that NIGHT",
            false,
        ),
        (
            "late",
            format!("{far}{MAP}\n\n{far}## Later that night\n\n{far}"),
            "Later that night",
            false,
        ),
        (
            "own",
            format!("{far}{MAP}\n\n{far}## Later that night\n\n{far}"),
            "Later that night",
            true,
        ),
        (
            "end",
            format!("{far}{MAP}\n\n{far}## Later that night\n\nEnd."),
            "Later that night",
            false,
        ),
        ("gone", far.clone(), "Later that night", false),
    ] {
        let landing = pane.borrow().landing().clone();
        let words = Rc::new(RefCell::new(String::from("Before")));
        let shown = words.clone();
        let scroll = show_scrolled(&mut shell, 420., move |column| {
            let file = crate::lookup::NoteFile::new(note, "Note.md");
            let reader = kit::markdown(id, shown.borrow().clone()).document(file);
            reader.lands(&landing).jump_in(column).into_any_element()
        });
        *words.borrow_mut() = body;
        shell.draw_before_delivery(|_, cx| {
            pane.borrow_mut()
                .ask(note, note, Some(asked.to_owned()), &scroll);
            cx.notify();
        });
        let early = scroll.offset().y;
        if dm_scrolls {
            scroll.set_offset(point(px(0.), early + px(100.)));
        }
        shell.settle();
        assert_eq!(pane.borrow().pending(), None, "{id}: the jump is over");
        match id {
            "gone" => assert_eq!(scroll.offset().y, px(0.)),
            "own" => assert_eq!(scroll.offset().y, early + px(100.)),
            "end" => {
                assert_eq!(scroll.offset().y, -scroll.max_offset().y);
                assert!(top(&mut shell, &scroll).is_some_and(|y| y > px(1.)));
            }
            _ => assert!(
                top(&mut shell, &scroll).is_some_and(|y| y.abs() < px(1.)),
                "{id}"
            ),
        }
    }

    // A passage reached by a jump has its own underline, even with Find closed.
    let excerpt = std::cell::OnceCell::new();
    show_scrolled(&mut shell, MEASURE, move |column| {
        let visit = excerpt.get_or_init(|| kit::markdown::Excerpt::new(note, 0..5, column).kept());
        kit::markdown("marked", "North gate")
            .document(crate::lookup::NoteFile::new(note, "Note.md"))
            .excerpt(Some(visit))
            .into_any_element()
    });
    let row = line(&mut shell, "North gate");
    let picture = shell.capture_pixels("reader-jump__marked-passage__1200x800");
    assert!(
        shell.paints(&picture, row, colors().result.warning),
        "a passage has an underline before the DM selects any text"
    );
    assert!(shell.paints(&picture, row, colors().found));
}

/// A long note builds only the rows near its view, and the keyboard still reaches every control.
#[test]
fn the_keyboard_reaches_controls_far_from_the_view() {
    let mut shell = indexed("markdown-far-tab", Seed::World);
    let art = Art::new(300, 160);
    art.draws(&mut shell, &["map"]);
    let far = TRAIL.repeat(60);
    let ford = |n| format!("[Ford {n}](https://example.com/{n}) on a line.\n\n");
    let table = "<!-- splat:rolls key=far_ford dice=1d100 -->\n\n| d100 | Result |\n| --- | --- |\n| 1-50 | The ford is low. |\n| 51-100 | The ford is high. |\n\n";
    let source = [
        ford(1),
        far.clone(),
        ford(2),
        far.clone(),
        table.into(),
        far.clone(),
        format!("{MAP}\n\n"),
        far,
        ford(3),
    ];
    let (_, scroll) = show_words(&mut shell, "far", MEASURE, source.concat());
    let in_view = |shell: &mut Shell, name: &str| {
        let link = shell.expect_bounds(name, "the control is drawn");
        let column = scroll.bounds();
        assert!(
            link.top() >= column.top() && link.bottom() <= column.bottom(),
            "{name}"
        );
    };
    scroll_part(&mut shell, &scroll, 1.);
    shell.expect_no_target("Ford 2", "a row far from the view is not built");
    shell.click("Before");
    for name in ["Ford 1", "Ford 2"] {
        shell.press("tab");
        assert_eq!(ring().as_deref(), Some(name));
        in_view(&mut shell, name);
    }
    scroll_part(&mut shell, &scroll, 1.);
    assert_eq!(
        ring().as_deref(),
        Some("Ford 2"),
        "the link keeps the keyboard out of view"
    );
    shell.press("shift-tab");
    assert_eq!(ring().as_deref(), Some("Ford 1"));
    scroll_part(&mut shell, &scroll, 0.);
    shell.click("After");
    shell.press("shift-tab");
    assert_eq!(ring().as_deref(), Some("Ford 3"));
    in_view(&mut shell, "Ford 3");
    // A typed roll keeps the keyboard and its words while its row is far away.
    const ROLL: &str = "Your roll for Far ford";
    let near = |shell: &mut Shell| {
        scroll_part(shell, &scroll, 0.5);
        shell.scroll_into_view(ROLL);
    };
    near(&mut shell);
    shell.type_in(ROLL, "7");
    scroll_part(&mut shell, &scroll, 0.);
    shell.type_text("3");
    shell.click("Before");
    scroll_part(&mut shell, &scroll, 1.);
    near(&mut shell);
    shell.click(ROLL);
    shell.press("end enter");
    let rolled = result().expect("Enter rolled the typed number");
    assert!(rolled.contains("high"), "73 kept both its digits: {rolled}");
    // An open figure keeps its row, so the keyboard goes back to it.
    scroll_part(&mut shell, &scroll, 0.75);
    shell.scroll_into_view("The keep");
    shell.click("The keep");
    scroll_part(&mut shell, &scroll, 0.);
    shell.press("escape");
    shell.expect_no_target(FULL_SIZE, "Escape closes it");
    shell.press("enter");
    shell.expect_bounds(FULL_SIZE, "the figure has the keyboard again");
}

/// A change by a sync keeps the keyboard and a roll only on a control that is certainly the same.
#[test]
fn control_state_follows_its_control_through_a_change() {
    let mut shell = indexed("markdown-follow", Seed::World);
    let art = Art::new(40, 20);
    art.draws(&mut shell, &[]);
    let source = Rc::new(RefCell::new(format!(
        "{MAP}\n\n- [ ] Shut the gate\n\n\
         **Old Mirelock** waits by [Ford](https://example.com/ford) and [Mill](https://example.com/mill).\n\n\
         <!-- splat:rolls key=ferry_toll dice=2d6 -->\n\n| 2d6 | Toll |\n| --- | --- |\n\
         | 2-7 | One copper. |\n| 8-12 | One silver. |\n\n\
         See [the ferry][f] and *the plan* ([plan](https://a/plan.png)).\n\n\
         [f]: https://example.com/ferry\n"
    )));
    let opened = Rc::new(RefCell::new(Vec::new()));
    let (shown, written, followed) = (source.clone(), source.clone(), opened.clone());
    show_scrolled(&mut shell, MEASURE, move |column| {
        let (written, followed) = (written.clone(), followed.clone());
        kit::markdown("follow", shown.borrow().clone())
            .jump_in(column)
            .on_task_press(move |act, window, _| {
                let (at, mark) = (act.at, if act.done { " " } else { "x" });
                written.borrow_mut().replace_range(at + 1..at + 2, mark);
                window.refresh();
            })
            .on_target(move |target, _, _| {
                if let kit::markdown::LinkTarget::Url(url) = target {
                    followed.borrow_mut().push(url.clone());
                }
            })
            .into_any_element()
    });
    // The box's own write keeps its keyboard. After a sync, Space ticks no other task.
    tab_to(&mut shell, "image");
    shell.press("tab space");
    assert!(source.borrow().contains("- [x] Shut"));
    shell.press("space");
    let (one, two) = (
        "- [ ] Shut the gate\n",
        "- [ ] Pay the toll\n- [ ] Shut the gate\n",
    );
    assert!(source.borrow().contains(one));
    for (from, to) in [(one, two), (two, one), (one, "- [ ] Pay the toll\n")] {
        tab_to(&mut shell, "image");
        shell.press(if from == two { "tab tab" } else { "tab" });
        rewrite(&mut shell, &source, from, to);
        shell.press("space");
        assert!(
            source.borrow().contains(to),
            "{from} to {to}: {}",
            source.borrow()
        );
    }
    // A link keeps the keyboard through a new index, a new link and new words before it.
    tab_to(&mut shell, "Ford");
    shell.new_index_in_one_frame();
    shell.press("tab");
    assert_eq!(
        ring().as_deref(),
        Some("Mill"),
        "Tab goes on from Ford in the same frame"
    );
    shell.world_entry("NPCs/Old Mirelock.md", "npc", "");
    shell.reload_index(None);
    shell.expect_bounds("Old Mirelock", "the bold name is a link now");
    rewrite(
        &mut shell,
        &source,
        "**Old Mirelock**",
        "At dusk **Old Mirelock**",
    );
    assert_eq!(ring().as_deref(), Some("Mill"));
    shell.press("enter");
    assert_eq!(
        opened.borrow_mut().pop().as_deref(),
        Some("https://example.com/mill")
    );
    // A rewritten link, an equal link beside it and a new target are other links.
    let ford = "[Ford](https://example.com/ford)";
    for (name, from, to) in [
        (
            "Mill",
            "[Mill](https://example.com/mill)",
            "[Mill race](https://example.com/race)",
        ),
        ("Ford", ford, &format!("{ford} {ford}")),
        ("the ferry", "com/ferry", "com/barge"),
    ] {
        tab_to(&mut shell, name);
        rewrite(&mut shell, &source, from, to);
        assert_eq!(ring(), None, "{name}");
        shell.press("enter");
        assert!(opened.borrow().is_empty(), "{name}: {:?}", opened.borrow());
    }
    // New art moves the blocks. The typed roll keeps its words and the keyboard.
    const ROLL: &str = "Your roll for Ferry toll";
    shell.scroll_into_view(ROLL);
    shell.type_in(ROLL, "7");
    art.draws(&mut shell, &["map"]);
    shell.press("enter");
    let rolled = result().expect("Enter rolled the typed roll");
    assert!(rolled.contains("One copper"), "{rolled}");
    rewrite(
        &mut shell,
        &source,
        "*The keep*",
        "Rain all day.\n\n*The keep*",
    );
    assert_eq!(result(), Some(rolled), "the result stays with its table");
    rewrite(&mut shell, &source, "One copper.", "Two coppers.");
    assert_eq!(result(), None, "the result was another table's");
    tab_to(&mut shell, "plan");
    art.draws(&mut shell, &["map", "plan"]);
    shell.press("enter");
    assert!(
        ring().is_none() && opened.borrow().is_empty(),
        "the link is a figure now"
    );
}

/// The note's height is that of its rows laid out afresh, so the scroll bar and the view do not
/// move as the DM reads.
#[test]
fn placed_rows_keep_their_laid_out_heights() {
    const LONG: &str = "Mist hangs on the mill pond, and the miller swears that every night \
        for a month a lantern has moved along the far bank against the wind, slow as a cow, \
        and gone out by the weir. Nobody from the village has crossed to look.";
    let mut shell = Shell::new("markdown-carry", Seed::Empty);
    let art = Art::new(300, 160);
    art.draws(&mut shell, &["map"]);
    let far = "A line on the trail.\n\n".repeat(60);
    let body = format!(
        "{far}## Arrival\n\n1. **First**\n2. [The mill][mill]\n\n> Words by the ford.\n\n| Path | Water |\n| --- | --- |\n| Short | Deep |\n\n{MAP}\n\n{LONG}\n\n{far}{MAP}\n\n[mill]: https://example.com/mill\n"
    );
    let exact = |shell: &mut Shell, what: &str| {
        CHECK_EVERY_ROW.set(true);
        shell.settle();
        CHECK_EVERY_ROW.set(false);
        let placed = LAST_PLACED.with(|last| last.borrow().clone().unwrap());
        let (height, fresh) = (placed.bounds.size.height, placed.fresh.unwrap());
        assert!(
            (height - fresh).abs() < px(0.5),
            "{what}: {height:?} {fresh:?}"
        );
    };
    for width in [570., 205.] {
        let id = if width == 570. {
            "carry-wide"
        } else {
            "carry-narrow"
        };
        let (words, scroll) = show_words(&mut shell, id, width, body.clone());
        exact(&mut shell, "before the DM sees the far figure");
        let range = scroll.max_offset().y;
        for part in [0.5, 1., 0.] {
            scroll_part(&mut shell, &scroll, part);
            assert_eq!(scroll.max_offset().y, range, "a scroll changes no height");
        }
        for (from, to) in [
            ("1. **First**", "1. Inserted\n2. **First**"),
            ("[mill]: https", "[elsewhere]: https"),
            ("> Words by", "Words by"),
            ("| --- | --- |", "no delimiter"),
            ("## Arrival", "### Arrival"),
            (LONG, &format!("**{LONG}**")),
        ] {
            rewrite(&mut shell, &words, from, to);
            exact(&mut shell, from);
        }
        for scale in [1.25, 1.5, 1.] {
            shell.update(|_, window, _| window.set_scale_factor(scale));
            exact(&mut shell, "another scale");
        }
    }
}

/// A link's card waits, opens clear of its link, and goes with Escape, the pointer, a press or
/// the keyboard.
#[test]
fn a_link_card_waits_shows_beside_its_link_and_hides() {
    const CARD: &str = "Link card";
    let shown = WAIT + Duration::from_millis(50);
    let mut shell = Shell::sized("link-card", Seed::World, 960., 1080.);
    shell.expect_index();
    let note =
        "[[Verori|The home country]] lies past the river.\n\n[[Verori|The far road]] runs north.";
    show_words(&mut shell, "card-note", MEASURE, note.into());
    shell.update_and_notify(|root| root.app.lookup.open = true);
    let link = shell.expect_bounds("The home country", "the link");
    let away = point(px(900.), px(1000.));
    rest_pointer(&mut shell, link.center());
    shell.wait(WAIT / 2);
    rest_pointer(&mut shell, away);
    shell.wait(WAIT * 2);
    shell.expect_no_target(CARD, "a short rest");
    for end in ["escape", "leave", "right press", "press"] {
        rest_pointer(&mut shell, link.center());
        shell.wait(shown);
        let card = shell.expect_bounds(CARD, end);
        assert!(card.top() >= link.bottom(), "{card:?} {link:?}");
        match end {
            "escape" => shell.press("escape"),
            "leave" => rest_pointer(&mut shell, away),
            "press" => shell.click_at(link.center()),
            _ => shell.button_at(
                link.center(),
                gpui::MouseButton::Right,
                Modifiers::default(),
            ),
        }
        shell.expect_no_target(CARD, end);
        assert!(shell.lookup_open(), "Escape is the card's first");
        rest_pointer(&mut shell, away);
    }
    shell.press("escape");
    for (name, key) in [
        ("The far road", "shift-tab"),
        ("The home country", "escape"),
    ] {
        tab_to(&mut shell, name);
        shell.wait(shown);
        let link = shell.expect_bounds(name, "the link with the keyboard");
        assert!(shell.expect_bounds(CARD, name).top() >= link.bottom());
        shell.press(key);
    }
    shell.expect_no_target(CARD, "Escape hides the keyboard's card");
    // A wrapped link is one link: one wait, and a card clear of both lines. A press goes
    // through the card to the link under it.
    let wrapped = "[[Verori|the old home country of the river folk]] lies far.\n\n[[Verori|Below]]";
    show_words(&mut shell, "card-wrapped", 160., wrapped.into());
    let first = shell.expect_bounds("the old home country of the river folk", "the first line");
    let second = point(first.left() + px(4.), first.bottom() + px(6.));
    rest_pointer(&mut shell, first.center());
    shell.wait(WAIT / 2);
    rest_pointer(&mut shell, second);
    shell.wait(WAIT / 2 + Duration::from_millis(50));
    let card = shell.expect_bounds(CARD, "the wrapped link's card");
    assert!(!card.intersects(&first) && !card.contains(&second));
    let below = shell.expect_bounds(Query::link("Below"), "the link under the card");
    assert!(card.intersects(&below), "{card:?} {below:?}");
    shell.click_at(card.intersect(&below).center());
    assert!(shell.lookup_open());
    shell.expect_no_target(CARD, "the card went");
    shell.press("escape");
    // At the bottom right corner the card opens above its link, inside the window.
    shell.show_preview(Rc::new(|_, _, _| {
        let corner = kit::markdown("card-corner", "[[Verori|Home]] is far.");
        let page = kit::v_flex().size_full().bg(colors().page).p(L);
        let page = page.justify_end().items_end();
        page.child(div().w(px(120.)).child(corner))
            .into_any_element()
    }));
    let corner = shell.expect_bounds("Home", "the corner link");
    rest_pointer(&mut shell, corner.center());
    shell.wait(shown);
    let card = shell.expect_unclipped(CARD);
    assert!(card.bottom() <= corner.top(), "{card:?} {corner:?}");
    shell.capture("reader__link-card-corner__960x1080");
}

/// The card names the object that a press opens. A link to two notes or to none says so.
#[test]
fn a_link_card_names_what_its_press_opens() {
    use crate::lookup::card::{Card, LINK_MANY};
    let shown_after = WAIT + Duration::from_millis(50);
    let mut shell = Shell::sized("link-card-kinds", Seed::World, 1920., 1080.);
    shell.expect_index();
    let campaign = shell.campaign().path;
    let write = |path: &str, text: &str| {
        let path = campaign.join(path);
        splat_campaign::file_batch::outside::create(path, text).unwrap();
    };
    let note = |path: &str, fields: &str, body: &str| {
        let fields = format!("splat_id: {}\n{fields}", uuid::Uuid::new_v4());
        write(
            path,
            &splat::content::formats::fixture(path, &fields, body).unwrap(),
        );
    };
    note(
        "Creatures/Glass Heron.md",
        "splat_kind: creature\nsplat_name: Glass Heron\nsplat_creature: {size: medium, type: beast, cr_text: '2 (XP 450; PB +2)', movement_text: '20 ft., fly 60 ft.', hit_points_text: '27 (5d8 + 5)'}\nsplat_stats:\n  max_hp: {value: 27}\n  armor_class: {value: 14}\n  initiative: {value: 3}\n",
        "\n# Glass Heron\n\nIt wades in still pools.\n",
    );
    note(
        "Spells/Ember Thread.md",
        "splat_kind: spell\nsplat_name: Ember Thread\nsplat_spell: {level: 2, school: evocation, casting_time: Action, range_text: 60 feet, duration: up to 1 minute, concentration: true, ritual: false}\n",
        "\n# Ember Thread\n\n## description\n\nA line of light ties two foes.\n",
    );
    note(
        "Items/Lantern of Quiet.md",
        "splat_kind: item\nsplat_name: Lantern of Quiet\nsplat_item: {category: wondrous_item, rarity: rare}\n",
        "\n# Lantern of Quiet\n\nIts light makes no sound.\n",
    );
    let fords = ["Places/North/Twin Ford.md", "Places/South/Twin Ford.md"];
    for path in fords {
        write(path, "A ford over the river.\n");
    }
    shell.reload_index(None);
    let nowhere = shell.read_app(|app| {
        app.lookup
            .index()
            .map(|index| index.note_link("Nowhere Hall", None))
    });
    show_scrolled(&mut shell, MEASURE, move |column| {
        const SOURCE: &str = "[[Glass Heron]] waits.\n\n**Ember Thread** burns.\n\n[[Lantern of Quiet]] glows.\n\n[[Verori]] rules.\n\n[[Twin Ford]] floods.";
        let missing = kit::Link::object("card-missing", "Nowhere Hall", nowhere.clone());
        // A page can ask for places in the words without a menu that repairs a link.
        let probe = kit::markdown::SourceProbe::default();
        let note = kit::markdown("card-kinds", SOURCE)
            .jump_in(column)
            .source_probe(&probe);
        div().child(note).child(missing).into_any_element()
    });
    let card_of = |shell: &mut Shell, words: &str| {
        rest_pointer(shell, point(px(1800.), px(1000.)));
        let link = shell.expect_bounds(words, "the link").center();
        rest_pointer(shell, link);
        shell.wait(shown_after);
        shell.expect_unclipped("Link card");
        let card = shell.read_window(kit::link_card::shown_card);
        card.expect(words)
    };
    for (words, drawn) in [
        (
            "Glass Heron",
            &[
                "Creature",
                "CR 2 · AC 14 · HP 27 · 20 ft., fly 60 ft.",
                "It wades in still pools.",
            ][..],
        ),
        (
            "Ember Thread",
            &[
                "Level: 2",
                "Range: 60 feet",
                "Concentration: Yes",
                "A line of light ties two foes.",
            ],
        ),
        (
            "Lantern of Quiet",
            &["Wondrous Item, Rare", "Its light makes no sound."],
        ),
        ("Verori", &[]),
    ] {
        let card = card_of(&mut shell, words);
        for fact in drawn {
            assert!(shell.shows_text(fact), "{words}: {fact}");
        }
        shell.capture(&format!(
            "reader__link-card-{}__1920x1080",
            words.replace(' ', "-")
        ));
        shell.click(words);
        let opened = shell.read(|root| {
            let id = crate::gui::pages::lookup::reading(root)?;
            let index = root.app.lookup.index()?;
            index.card(&index.destination_of(id)?)
        });
        assert_eq!(
            opened,
            Some(card),
            "{words}: the press opens the card's object"
        );
        shell.press("escape");
    }
    assert_eq!(card_of(&mut shell, "Twin Ford"), Card::Many);
    assert!(shell.shows_text(LINK_MANY));
    assert!(!shell.has_text(|words| words.contains("Edit label")));
    assert_eq!(card_of(&mut shell, "Nowhere Hall"), Card::Missing);
    // The choice between two notes works from the keyboard.
    for path in fords {
        shell.click("Twin Ford");
        let choice = shell.expect_bounds(path, "a choice");
        let reached = (0..80).any(|_| {
            shell.press("tab");
            kit::probe::focused().is_some_and(|(bounds, _)| bounds.intersects(&choice))
        });
        assert!(reached, "Tab reaches {path}");
        shell.press("enter");
        let open = shell.read(crate::gui::pages::lookup::reading);
        assert_eq!(open, Some(crate::world::note_id(path)));
        shell.press("escape");
    }
    // The card follows an edit of its note.
    card_of(&mut shell, "Ember Thread");
    let path = campaign.join("Spells/Ember Thread.md");
    let before = std::fs::read_to_string(&path).unwrap();
    let more = "The thread glows until dawn.";
    std::fs::write(
        &path,
        before.replace("two foes.", &format!("two foes.\n\n{more}")),
    )
    .unwrap();
    shell.new_index_in_one_frame();
    shell.settle();
    shell.expect_unclipped("Link card");
    assert!(shell.shows_text(more));
}

/// A site can send a JPEG under a PNG name. The note draws it, so the full-size view does too.
#[test]
fn a_picture_with_another_extension_opens_full_size() {
    let mut shell = Shell::sized("picture-extension", Seed::Empty, 960., 640.);
    let art = Art::new(8, 8);
    let file = art.0.path().join("Figures/map.png");
    image::DynamicImage::new_rgb8(320, 160)
        .save_with_format(&file, image::ImageFormat::Jpeg)
        .unwrap();
    art.draws(&mut shell, &["map"]);
    show_words(&mut shell, "keep", MEASURE, MAP.to_owned());
    shell.click("The keep");
    let shown = shell.expect_bounds(
        FULL_SIZE,
        "the full-size view shows the picture that the note draws",
    );
    assert_eq!(
        shown.size.width,
        px(320.),
        "the picture opens at its own size"
    );
}

/// A phone stores an upright photo on its side, with a turn in its EXIF data.
#[test]
fn a_turned_photo_opens_upright_at_its_own_size() {
    use image::ImageEncoder as _;
    // One EXIF entry: orientation 6, a turn of 90 degrees.
    const TURNED: [u8; 26] = [
        0x49, 0x49, 0x2a, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
    ];
    let mut shell = Shell::sized("turned-photo", Seed::Empty, 960., 640.);
    let art = Art::new(8, 8);
    let mut bytes = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new(&mut bytes);
    encoder.set_exif_metadata(TURNED.to_vec()).unwrap();
    image::DynamicImage::new_rgb8(400, 200)
        .write_with_encoder(encoder)
        .unwrap();
    std::fs::write(art.0.path().join("Figures/map.jpg"), &bytes).unwrap();
    let links =
        "```json\n{\"splat_art\":1,\"links\":{\"https://a/map.png\":\"Figures/map.jpg\"}}\n```\n";
    std::fs::write(art.0.path().join(ART_FILE), links).unwrap();
    let index = Arc::new(ArtIndex::load([art.0.path()]));
    shell.update_and_notify(|root| crate::art::use_index(&root.ctx, index));
    show_words(&mut shell, "keep", MEASURE, MAP.to_owned());
    shell.click("The keep");
    let shown = shell.expect_bounds(FULL_SIZE, "the viewer is open").size;
    assert_eq!(
        (
            f32::from(shown.width).round(),
            f32::from(shown.height).round()
        ),
        (200., 400.),
        "the photo stands upright at its own size"
    );
}

#[test]
fn a_picture_that_cannot_be_read_says_so_in_the_note() {
    let mut shell = Shell::new("markdown-unreadable-figure", Seed::Empty);
    let art = Art::new(40, 20);
    std::fs::write(art.0.path().join("Figures/map.png"), "Half of a sync").unwrap();
    art.draws(&mut shell, &["map"]);
    show_words(&mut shell, "unreadable", MEASURE, MAP.into());
    shell.capture("reader-figure-unreadable");
    shell.expect_bounds("The keep", "the place of the picture");
    assert!(
        shell.has_text(|words| words.contains("Cannot read image")),
        "the note says that Splat cannot read the picture"
    );
    let explains = |shell: &mut Shell| {
        shell.has_text(|words| words.contains("map.png") && words.contains("F5"))
    };
    let in_note = explains(&mut shell);
    shell.click("The keep");
    shell.capture("reader-figure-unreadable-viewer");
    shell.expect_unclipped("Close");
    assert!(!shell.has_text(|words| words.contains("Wheel to zoom")));
    shell.expect_no_target("Zoom in", "there is no picture to zoom");
    assert!(
        in_note && explains(&mut shell),
        "name the file and how to retry in both places"
    );
    shell.press("escape");
    shell.expect_unclipped("The keep");
}
