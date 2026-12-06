//! The Reader's screenshots and interaction tests: the Markdown view and the entry views, drawn
//! in place of the page (`State::preview`) at the widths the scenarios show them.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::Preview;
use crate::fixtures::Seed;
use crate::gui::harness::Shell;
use crate::gui::kit;
use crate::gui::theme::{L, READER_MEASURE, colors};
use gpui::{IntoElement, ParentElement, Styled, div, px};
use std::rc::Rc;

/// The gallery's note, as its Read column shows it.
const NOTE: &str = "# Session 4: The Old Mill

2026-11-02, The Emberfall Marches

## Plan for tonight

*How does the session begin? Start close to the action.*

## What happened

We reached *the old mill* at dusk. **Oren** lit the lamps, and ***nobody*** spoke. The road behind us was covered in ash, and it stayed that way until the wolves came down from the ridge.

- Roll `1d20 + 5` for the bridge
- Bridge Ambush left two wolves
- ~~Kestrel has the key~~ The key is lost
-

> The miller said the road was covered in ash.

### Later that night

See [the map](https://example.com) for the road north.

```
Reward: 40 gp
```
";

/// The gallery's Markdown tab: its tab strip, the note's source in the editor (Write) and the
/// same note read (Read), side by side.
#[test]
fn gallery_markdown() {
    use crate::gui::theme::{M, S};
    let mut shell = Shell::new("gallery", Seed::Empty);
    let preview: Preview = Rc::new(|_, _, _| {
        let column = |label: &'static str, part: gpui::AnyElement| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .gap(S)
                .child(kit::label(label, 0))
                .child(div().flex_1().min_h_0().child(part))
        };
        div()
            .size_full()
            .bg(colors().page)
            .p(M)
            .flex()
            .flex_col()
            .gap(S)
            .child(kit::Segmented::new(
                "gallery-tabs",
                ["Tokens", "Components", "Messages", "Markdown"],
                3,
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .gap(L)
                    .child(column(
                        "Write",
                        kit::TextEditor::new("gallery-write", NOTE)
                            .markdown_source()
                            .fill()
                            .into_any_element(),
                    ))
                    .child(column(
                        "Read",
                        kit::markdown("note", NOTE).into_any_element(),
                    )),
            )
            .into_any_element()
    });
    shell.update(|root, _, cx| {
        root.pages.reader.preview = Some(preview);
        cx.notify();
    });
    shell.settle();
    assert!(shell.bounds("Markdown").is_some(), "the tab strip shows");
    shell.capture("gallery__07-markdown__1200x800");
}

/// Show `part` in place of the page in a scroll column `width` wide; the column's handle.
fn show_scrolled(
    shell: &mut Shell,
    width: f32,
    part: impl Fn(&gpui::ScrollHandle) -> gpui::AnyElement + 'static,
) -> gpui::ScrollHandle {
    use gpui::{InteractiveElement, StatefulInteractiveElement};
    let scroll = gpui::ScrollHandle::new();
    let column = scroll.clone();
    let preview: Preview = Rc::new(move |_, _, _| {
        div()
            .size_full()
            .bg(colors().page)
            .p(L)
            .child(crate::gui::kit::scroll::taking_asks(
                &column,
                div()
                    .id("reader-column")
                    .w(px(width))
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&column)
                    .child(part(&column)),
            ))
            .into_any_element()
    });
    shell.update(|root, _, cx| {
        root.pages.reader.preview = Some(preview);
        cx.notify();
    });
    shell.settle();
    scroll
}

/// Wait for the campaign's content index (`Shell::wait_for_index`).
fn with_index(shell: &mut Shell) {
    shell.wait_for_index();
}

/// Press the start of the linked paragraph whose words start with `start`.
fn press_words(shell: &mut Shell, start: &str) {
    let name = crate::gui::kit::probe::names()
        .into_iter()
        .find(|name| name.starts_with(start))
        .unwrap_or_else(|| panic!("no linked paragraph starts with {start:?}"));
    let bounds = shell.bounds(&name).expect("the paragraph's place");
    shell.click_at(gpui::point(
        bounds.left() + px(8.0),
        bounds.top() + px(10.0),
    ));
}

/// A note link: its target is at least `MIN_TARGET` high; a press opens its note in Lookup, and
/// so do Tab to it (with the focus ring) and Enter.
#[test]
fn a_note_link_opens_its_note_in_lookup() {
    let mut shell = Shell::new("markdown-links", Seed::World);
    with_index(&mut shell);
    const SOURCE: &str = concat!(
        "[[Verori|The home country]] lies past the river.\n\n",
        "**Oaken Gate** stands by [[Verori|the home road]].\n\n",
        "Wide ravens fly.\n\n",
        "- Listed birds\n\n",
        "| Wing | Count |\n| --- | --- |\n| Feathers | Two |\n\n",
        "The road north is long.",
    );
    let pressed = Rc::new(std::cell::RefCell::new(Vec::new()));
    let observed = pressed.clone();
    // The note in a scroll column it knows (its links are Tab stops that come into its view).
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |column| {
        let observed = observed.clone();
        kit::markdown("setting", SOURCE)
            // Compact prose has 22 px lines: the target is still 24 px high.
            .compact()
            .jump_in(column)
            .on_press_source(move |at, _, _, _| observed.borrow_mut().extend(at))
            .into_any_element()
    });
    let link = shell.bounds("The home country").expect("the link's target");
    // Unchanged frames find no link in the index and build no link target again.
    let work = || {
        (
            kit::markdown::RESOLVES.with(std::cell::Cell::get),
            kit::markdown::TARGET_BUILDS.with(std::cell::Cell::get),
            kit::markdown::MEASURES.with(std::cell::Cell::get),
            kit::markdown::PREPARES.with(std::cell::Cell::get),
            // Layout roots: the targets of an unchanged paragraph are laid out in the window's
            // one layout pass.
            kit::markdown::ROOTS.with(std::cell::Cell::get),
        )
    };
    let quiet = |shell: &mut Shell| {
        let before = work();
        for _ in 0..3 {
            shell.update(|_, _, cx| cx.notify());
        }
        assert_eq!(
            work(),
            before,
            "an unchanged frame does the link work again"
        );
    };
    quiet(&mut shell);
    assert!(
        link.size.height >= crate::gui::theme::MIN_TARGET,
        "the link's target is at least 24 px high: {link:?}"
    );
    let words = crate::gui::kit::probe::names()
        .into_iter()
        .find(|name| name.starts_with("The road north"));
    assert!(
        words.is_none(),
        "an unlinked paragraph has no target of its own"
    );
    // Tab reaches the link, which shows the ring; Enter opens its note.
    let ring = format!("{}The home country", kit::markdown::FOCUSED);
    for _ in 0..80 {
        if shell.bounds(&ring).is_some() {
            break;
        }
        shell.press("tab");
    }
    assert!(shell.bounds(&ring).is_some(), "Tab reaches the link");
    shell.press("enter");
    assert!(
        shell.read(|root| root.app.lookup.open),
        "Enter on the link routes it to Lookup"
    );
    shell.press("escape");
    assert!(!shell.read(|root| root.app.lookup.open));
    press_words(&mut shell, "The home country");
    assert!(
        shell.read(|root| root.app.lookup.open),
        "the frame logic routed the pressed note link to Lookup"
    );
    assert!(
        pressed.borrow().is_empty(),
        "a link press reports no source byte"
    );
    shell.press("escape");
    // A new index (a saved note, a sync) makes the document again: the link keeps its target in
    // the very frame the index lands in, and a press held across the landing opens its note at
    // the release.
    let generation = |shell: &mut Shell| {
        shell.read(|root| root.app.lookup.index().map(|index| index.generation()))
    };
    let old = generation(&mut shell);
    shell.new_index_in_one_frame();
    assert_ne!(generation(&mut shell), old, "a new index landed");
    assert_eq!(
        shell.bounds("The home country"),
        Some(link),
        "the link has its target in the frame a new index lands in"
    );
    shell.settle();
    use crate::gui::harness::MouseInput::{Down, Up};
    let none = gpui::Modifiers::default();
    shell.mouse(Down, link.center(), none);
    let old = generation(&mut shell);
    shell.new_index_in_one_frame();
    assert_ne!(generation(&mut shell), old, "a new index landed");
    shell.settle();
    shell.mouse(Up, link.center(), none);
    assert!(
        shell.read(|root| root.app.lookup.open),
        "a press held across a new index opens its note at the release"
    );
    shell.press("escape");
    // A new note makes the bold name before a held link a link of its own: the held link still
    // opens its own note at the release, and the new link takes no part of the press.
    let shown = |shell: &mut Shell| {
        shell.read(|root| {
            let id = crate::gui::pages::lookup::reading(root)?;
            let index = root.app.lookup.index()?;
            Some(index.items[index.position(id)?].entry.name.clone())
        })
    };
    let campaign = shell.read(|root| root.app.campaigns.active_campaign().unwrap().path);
    std::fs::write(
        campaign.join("Oaken Gate.md"),
        crate::library::note_text("Oaken Gate", "rule", None),
    )
    .unwrap();
    assert!(
        shell.bounds("Oaken Gate").is_none(),
        "a bold name, not a link"
    );
    let road = shell
        .bounds("the home road")
        .expect("the second link's target");
    shell.mouse(Down, road.center(), none);
    shell.new_index_in_one_frame();
    assert!(
        shell.bounds("Oaken Gate").is_some(),
        "the new index makes the bold name a link"
    );
    shell.settle();
    shell.mouse(Up, road.center(), none);
    assert_eq!(
        shown(&mut shell).as_deref(),
        Some("Verori"),
        "a press held while a link appears before it opens its own note"
    );
    shell.press("escape");
    let drawn = |shell: &mut Shell, words| {
        shell
            .texts()
            .into_iter()
            .find(|(text, _)| text == words)
            .expect("drawn words")
            .1
    };
    let ravens = drawn(&mut shell, "Wide ravens fly.");
    let mut advance = px(0.0);
    shell.update(|_, window, _| {
        use crate::gui::theme::Type;
        let role = Type::ProseCompact;
        advance = window
            .text_system()
            .shape_line(
                "Wi".into(),
                role.size(),
                &[gpui::TextRun {
                    len: 2,
                    font: crate::gui::theme::font(
                        role.family(),
                        gpui::FontWeight::NORMAL,
                        gpui::FontStyle::Normal,
                    ),
                    color: colors().text,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            )
            .x_for_index(1);
    });
    let start = SOURCE.find("Wide").unwrap();
    for (x, expected) in [(advance / 4.0, start), (advance * 0.75, start + 1)] {
        shell.click_at(gpui::point(ravens.left() + x, ravens.center().y));
        assert_eq!(
            pressed.borrow_mut().pop(),
            Some(expected),
            "a word press picks the nearer source caret"
        );
    }
    shell.click_at(gpui::point(ravens.right() - px(2.0), ravens.center().y));
    assert_eq!(
        pressed.borrow_mut().pop(),
        Some(start + "Wide ravens fly.".len()),
        "a press to the right uses the line end"
    );
    let listed = drawn(&mut shell, "Listed birds");
    shell.click_at(gpui::point(listed.left() - px(8.0), listed.center().y));
    assert_eq!(
        pressed.borrow_mut().pop(),
        SOURCE.find("Listed"),
        "a list mark press uses the first caret"
    );
    let table = drawn(&mut shell, "Feathers");
    shell.click_at(table.center());
    assert_eq!(
        pressed.borrow_mut().pop(),
        SOURCE.find("| Feathers"),
        "a table press uses the source row start"
    );
    let bottom = drawn(&mut shell, "The road north is long.").bottom();
    shell.click_at(gpui::point(ravens.left() + px(4.0), bottom + px(2.0)));
    assert_eq!(
        pressed.borrow_mut().pop(),
        Some(SOURCE.len()),
        "a press below the last block uses its source end"
    );
    assert!(
        pressed.borrow().is_empty(),
        "each press reports at most one source position"
    );
    quiet(&mut shell);
    // The same note where no scroll column is known: its link is pressable but no Tab stop, as
    // nothing could bring it into view.
    shell.press("escape");
    show_scrolled(&mut shell, f32::from(READER_MEASURE), |_| {
        kit::markdown("loose", "[[Verori|The home country]] lies past the river.")
            .compact()
            .into_any_element()
    });
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    for _ in 0..40 {
        shell.press("tab");
        assert!(
            shell.bounds(&ring).is_none(),
            "a link with no scroll column takes no keyboard"
        );
    }
    // A note link and a dice link with no space between them: a press 1 px inside either side of
    // their boundary acts on that one only.
    shell.press("escape");
    let dice = crate::content::dice_text::RollLink::d20(
        crate::content::dice_text::D20::Check,
        6,
        "Strength",
    );
    // Two pairs: a note link before a dice link, and a short note link right before a dice link
    // whose words start with punctuation (the short link's room never takes its neighbour's).
    for (pair, note_words, roll_words, side_by_side) in [
        (
            "pair",
            "homeland",
            "+6",
            format!("Go [[Verori|homeland]]{} now.", dice.markdown("+6")),
        ),
        (
            "short",
            "A",
            "...more",
            format!("Go [[Verori|A]]{} now.", dice.markdown("...more")),
        ),
    ] {
        let built = work();
        show_scrolled(&mut shell, f32::from(READER_MEASURE), move |_| {
            kit::markdown(pair, side_by_side.clone())
                .entry("Pair")
                .into_any_element()
        });
        let now = work();
        assert!(
            now.1 > built.1 && now.2 > built.2,
            "a new linked paragraph builds and measures its targets"
        );
        quiet(&mut shell);
        let note = shell.bounds(note_words).expect("the note link");
        let roll = shell.bounds(roll_words).expect("the dice link");
        assert!(
            note.right() <= roll.left(),
            "the targets do not overlap: {note:?} {roll:?}"
        );
        for (at, opens, rolls) in [
            (
                gpui::point(note.right() - px(1.0), note.center().y),
                true,
                false,
            ),
            (
                gpui::point(roll.left() + px(1.0), roll.center().y),
                false,
                true,
            ),
        ] {
            shell.press("escape");
            let asks = crate::rolls::ASKS.with(std::cell::Cell::get);
            shell.click_at(at);
            assert_eq!(
                shell.read(|root| root.app.lookup.open),
                opens,
                "{pair}: the note link at {at:?}"
            );
            assert_eq!(
                crate::rolls::ASKS.with(std::cell::Cell::get) > asks,
                rolls,
                "{pair}: the dice link at {at:?}"
            );
        }
    }
    shell.press("escape");
    // A link that wraps: a press on the first glyph of its next line follows it too.
    shell.press("escape");
    assert!(!shell.read(|root| root.app.lookup.open));
    show_scrolled(&mut shell, 150.0, |_| {
        kit::markdown("narrow", "Go [[Verori|homeland]] or [[Verori|Verori]] now.")
            .compact()
            .into_any_element()
    });
    let words = shell
        .texts()
        .into_iter()
        .find(|(words, _)| words.starts_with("Go"))
        .map(|(_, bounds)| bounds)
        .expect("the narrow paragraph");
    let first = shell.bounds("homeland").expect("the first link");
    let lines = (words.size.height / first.size.height).round();
    assert!(lines >= 2.0, "the paragraph wraps: {words:?}");
    let second = shell.bounds("Verori").expect("the second link");
    assert!(
        second.top() > first.top(),
        "the second link starts the next line: {second:?}"
    );
    shell.click_at(gpui::point(words.left() + px(1.0), second.center().y));
    assert!(
        shell.read(|root| root.app.lookup.open),
        "the first glyph of a link's line is part of its target"
    );
    // A reader with no press handler and no written spacing.
    shell.update(|root, _, cx| {
        root.app.lookup.open = false;
        cx.notify();
    });
    show_scrolled(&mut shell, f32::from(READER_MEASURE), |column| {
        kit::markdown("setting-plain", SOURCE)
            .compact()
            .jump_in(column)
            .into_any_element()
    });
    shell.click("The home country");
    assert!(
        shell.read(|root| root.app.lookup.open),
        "a plain reader's note link opens Lookup"
    );
}

#[test]
fn a_markdown_hole_moves_without_measuring_the_document_again() {
    use crate::gui::theme::Type;
    use std::cell::RefCell;

    const SOURCE: &str = concat!(
        "[Some linked words](https://example.test)\n\n",
        "> Quoted words\n\n",
        "- Listed words\n\n",
        "Last words.",
    );
    let mut shell = Shell::new("markdown-hole", Seed::Empty);
    let range = Rc::new(RefCell::new(0..SOURCE.find('\n').unwrap()));
    let draw = range.clone();
    let pressed = Rc::new(std::cell::Cell::new(false));
    let observe = pressed.clone();
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |_| {
        let observe = observe.clone();
        kit::markdown("hole", SOURCE)
            .on_press_source(move |at, _, _, _| observe.set(observe.get() || at.is_some()))
            .hole(
                draw.borrow().clone(),
                kit::text(Type::Prose, colors().text, "The replacement"),
            )
            .into_any_element()
    });
    let text = |shell: &mut Shell, name: &str| {
        let mut hits = shell.texts().into_iter().filter(|(words, _)| words == name);
        let at = hits.next().map(|(_, bounds)| bounds);
        assert!(
            hits.next().is_none(),
            "the replacement appears at most once"
        );
        at
    };
    let work = || {
        (
            kit::markdown::PREPARES.with(std::cell::Cell::get),
            kit::markdown::MEASURES.with(std::cell::Cell::get),
        )
    };
    // The campaign's index and Lookup's file check settle first: a load in flight prepares the
    // words again and would count in the work sampled below.
    with_index(&mut shell);
    let left = text(&mut shell, "Last words.").unwrap().left();
    assert_eq!(text(&mut shell, "The replacement").unwrap().left(), left);
    assert!(text(&mut shell, "Some linked words").is_none());
    let replacement = text(&mut shell, "The replacement").unwrap();
    shell.click_at(replacement.center());
    assert!(!pressed.get(), "a press in the hole belongs to its element");
    let quote = SOURCE.find('>').unwrap();
    let list = SOURCE.find('-').unwrap();
    let before = work();
    *range.borrow_mut() = quote..list;
    shell.update(|_, _, cx| cx.notify());
    assert_eq!(
        work(),
        before,
        "moving the hole does no preparation or measurement"
    );
    assert!(text(&mut shell, "Some linked words").is_some());
    assert!(text(&mut shell, "Quoted words").is_none());
    assert!(text(&mut shell, "The replacement").unwrap().left() > left);
    *range.borrow_mut() = list..list;
    shell.update(|_, _, cx| cx.notify());
    assert!(text(&mut shell, "Listed words").is_none());
    assert_eq!(text(&mut shell, "The replacement").unwrap().left(), left);
    *range.borrow_mut() = SOURCE.len()..SOURCE.len();
    shell.update(|_, _, cx| cx.notify());
    assert!(text(&mut shell, "Listed words").is_some());
    assert!(
        text(&mut shell, "The replacement").unwrap().top()
            >= text(&mut shell, "Last words.").unwrap().bottom()
    );
    assert_eq!(
        work(),
        before,
        "moving the hole does no preparation or measurement"
    );

    let last = SOURCE.find("Last words.").unwrap();
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |_| {
        kit::markdown("start-plain", SOURCE)
            .start(last)
            .into_any_element()
    });
    let plain_last_visible = text(&mut shell, "Last words.").is_some();
    let plain_prefix_hidden = text(&mut shell, "Some linked words").is_none();
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |_| {
        kit::markdown("start-beyond", SOURCE)
            .start(usize::MAX)
            .into_any_element()
    });
    for hidden in [
        "Some linked words",
        "Quoted words",
        "Listed words",
        "Last words.",
    ] {
        assert!(
            text(&mut shell, hidden).is_none(),
            "{hidden} lies before the start"
        );
    }
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |_| {
        kit::markdown("start-with-hole", SOURCE)
            .written()
            .start(last)
            .hole(
                0..SOURCE.find('\n').unwrap(),
                kit::text(Type::Prose, colors().text, "Hidden source"),
            )
            .into_any_element()
    });
    assert!(text(&mut shell, "Last words.").is_some());
    let prefix_hole_hidden = text(&mut shell, "Hidden source").is_none();
    const PARTS: &str = "- [ ] Climb\n- Rope\n\n| Stone | Twig |\n|---|---|\n| One | Two |\n\n```\nChalk\n```\n\n> First fir\n>\n> Second fir\n\n- [ ] Land\n\nEnd here.";
    let window = Rc::new(std::cell::Cell::new(0));
    let rendered = window.clone();
    let probe = kit::markdown::SourceProbe::default();
    let drawn = probe.clone();
    let task = Rc::new(std::cell::Cell::new(None));
    let ticked = task.clone();
    let press = Rc::new(std::cell::Cell::new(None));
    let clicked = press.clone();
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |_| {
        let ticked = ticked.clone();
        let clicked = clicked.clone();
        kit::markdown("start-interior", PARTS)
            .written()
            .start(rendered.get())
            .source_probe(&drawn)
            .on_task_press(move |act, _, _| ticked.set(Some(act.at())))
            .on_press_source(move |at, _, _, _| clicked.set(at))
            .into_any_element()
    });
    let last_at = PARTS.find("End here").unwrap();
    let warm = work();
    let quote_indent = text(&mut shell, "Second fir").unwrap().left();
    assert!(quote_indent > text(&mut shell, "End here.").unwrap().left());
    for part in ["Climb", "One", "Chalk", "First fir", "> Second fir"] {
        let start = PARTS.find(part).unwrap();
        window.set(start);
        shell.update(|_, _, cx| cx.notify());
        shell.settle();
        assert!(
            probe.point(4).is_none(),
            "hidden task has no hit target at {part}"
        );
        assert!(
            probe.point(last_at + 1).is_some(),
            "later paragraph still has a source hit at {part}"
        );
        assert_eq!(text(&mut shell, "Second fir").unwrap().left(), quote_indent);
        assert_eq!(
            work(),
            warm,
            "changing only the start must reuse warm layouts"
        );
    }
    let pos = probe.point(last_at + 2).unwrap();
    shell.click_at(gpui::point(pos.x, pos.y + Type::Prose.line() / 2.0));
    assert_eq!(press.get(), Some(last_at + 2));
    shell.click("Open task: Land");
    assert_eq!(task.get(), PARTS.rfind("[ ]"));
    assert_eq!(
        (plain_last_visible, plain_prefix_hidden, prefix_hole_hidden),
        (true, true, true),
        "plain start must show the suffix, and a hole wholly above start must disappear"
    );
    // A reader whose words change: the drawn words follow, also at the same length. The same
    // words in a new string prepare nothing.
    let words = Rc::new(RefCell::new("Ash stands by the ford.".to_owned()));
    let shown = words.clone();
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |_| {
        kit::markdown("changing", shown.borrow().clone()).into_any_element()
    });
    assert!(text(&mut shell, "Ash stands by the ford.").is_some());
    let before = work();
    shell.update(|_, _, cx| cx.notify());
    assert_eq!(
        work(),
        before,
        "the same words in a new string prepare nothing"
    );
    *words.borrow_mut() = "Elm stands by the ford.".to_owned();
    shell.update(|_, _, cx| cx.notify());
    assert!(
        text(&mut shell, "Elm stands by the ford.").is_some(),
        "the changed words are drawn"
    );
    assert!(text(&mut shell, "Ash stands by the ford.").is_none());
}

#[test]
fn written_markdown_keeps_the_source_line_positions() {
    use crate::gui::theme::Type;

    const SOURCE: &str = concat!(
        "\n",
        "# A title\n",
        "\n  \n",
        "First line\n",
        "second [linked words](https://example.test)\n",
        "- One bird\n",
        "- Two birds\n",
        "\n",
        "## A section\n",
        "## \n",
        "- \n",
        "<!-- one\n",
        "two -->\n",
        "\n",
        "```\n",
        "call();\n",
        "```\n",
        "\n",
        "---\n",
        "The last line.\n",
        "\n",
    );
    let mut shell = Shell::new("markdown-written", Seed::Empty);
    let range = Rc::new(std::cell::Cell::new(None));
    let opened = range.clone();
    let column = show_scrolled(&mut shell, f32::from(READER_MEASURE), move |_| {
        let mut note = kit::markdown("written", SOURCE).written();
        if let Some(at) = opened.get() {
            note = note.hole(
                at..at,
                div().h(Type::Prose.line() * 2.0).child("The editor"),
            );
        }
        note.into_any_element()
    });
    let top = div_positions(&mut shell);
    let line = Type::Prose.line();
    let title = top("A title");
    assert_eq!(
        title,
        column.bounds().top() + line,
        "written Markdown keeps the source line position after a leading blank"
    );

    let first = title + Type::Title.line() + line * 2.0;
    let section = first + line * 5.0;
    let comment = section + Type::Section.line() * 2.0 + line;
    // The words in the code block follow its first fence line.
    let code = comment + line * 4.0;
    for (words, y) in [
        ("First line\nsecond linked words", first),
        ("One bird", first + line * 2.0),
        ("Two birds", first + line * 3.0),
        ("A section", section),
        ("⋯", comment),
        ("\ncall();\n", code - line),
        ("The last line.", code + line * 4.0),
    ] {
        assert_eq!(
            top(words),
            y,
            "written Markdown keeps the source line position of {words:?}"
        );
    }
    let first_blank = SOURCE.find("\n  \n").unwrap();
    range.set(Some(first_blank));
    shell.update(|_, _, cx| cx.notify());
    let after = div_positions(&mut shell);
    assert_eq!(
        after("One bird"),
        top("One bird"),
        "a blank run can take a hole of the same height without moving later text"
    );
}

fn div_positions(shell: &mut Shell) -> impl Fn(&str) -> gpui::Pixels + use<> {
    let rectangles = shell.texts();
    move |words| {
        rectangles
            .iter()
            .find(|(drawn, _)| drawn == words)
            .unwrap_or_else(|| panic!("no drawn text {words:?} in {rectangles:?}"))
            .1
            .top()
    }
}

#[test]
fn markdown_task_boxes_take_the_press_and_words_keep_its_click_count() {
    use crate::gui::theme::MIN_TARGET;
    use std::cell::RefCell;

    const SOURCE: &str = "-   [ ] Count the rook.\n- [x] Keep the map.";
    let mut shell = Shell::new("markdown-task-press", Seed::Empty);
    let task = Rc::new(RefCell::new(Vec::new()));
    let words = Rc::new(RefCell::new(Vec::new()));
    let on_task = task.clone();
    let on_words = words.clone();
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |_| {
        let on_task = on_task.clone();
        let on_words = on_words.clone();
        kit::markdown("tasks", SOURCE)
            .compact()
            .on_task_press(move |act, _, _| on_task.borrow_mut().push(act.at()))
            .on_press_source(move |at, event, _, _| {
                on_words.borrow_mut().push((at, event.click_count))
            })
            .into_any_element()
    });
    let open = shell
        .bounds("Open task: Count the rook.")
        .expect("the open task is a control");
    assert!(open.size.width >= MIN_TARGET && open.size.height >= MIN_TARGET);
    shell.click_at(open.center());
    assert_eq!(
        task.borrow().as_slice(),
        &[SOURCE.find('[').unwrap()],
        "a task press reports its opening bracket"
    );
    assert_eq!(
        words.borrow().as_slice(),
        &[(None, 1)],
        "a task press is a control's: it gives no source byte"
    );
    words.borrow_mut().clear();
    let drawn = shell
        .texts()
        .into_iter()
        .find(|(words, _)| words == "Count the rook.")
        .unwrap()
        .1;
    shell.click_at_count(gpui::point(drawn.left() + px(1.0), drawn.center().y), 2);
    assert_eq!(
        words.borrow().as_slice(),
        &[(Some(SOURCE.find("Count").unwrap()), 2)],
        "a word press reports the same click count"
    );
    // R1: a held task box and a held link act only at a release that ends their own press in
    // the same generation of the words: not after new words, not at a release on the other
    // control, not after a key; a press held long acts, and so does one held across new art
    // (the same words, resolved again). The new art makes a figure of a link in a paragraph
    // above the drawn ones, so every block after it gets another number (and every control
    // another element id) between the press and the release. With a jump column (it takes the
    // keys) and without one.
    use crate::gui::harness::MouseInput::{Down, Up};
    use std::cell::Cell;
    let none = gpui::Modifiers::default();
    with_index(&mut shell);
    let art_root = tempfile::tempdir().unwrap();
    std::fs::create_dir(art_root.path().join("Figures")).unwrap();
    image::DynamicImage::new_rgb8(40, 20)
        .save(art_root.path().join("Figures/map.png"))
        .unwrap();
    std::fs::write(
        art_root.path().join(splat::content::art::ART_FILE),
        "```json\n{\"splat_art\":1,\"links\":{\"https://a/map.png\":\"Figures/map.png\"}}\n```\n",
    )
    .unwrap();
    let art = std::sync::Arc::new(splat::content::art::ArtIndex::load([art_root.path()]));
    const ABOVE: &str = "*The keep* ([image](https://a/map.png))\n\n";
    for jump in [true, false] {
        let source = Rc::new(RefCell::new(format!(
            "{ABOVE}- [ ] Shut the gate\n\nFollow [Map](https://example.org/map) today.\n\nLast line."
        )));
        let (tasks, links) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let (shown, on_task, on_link) = (source.clone(), tasks.clone(), links.clone());
        show_scrolled(&mut shell, f32::from(READER_MEASURE), move |column| {
            let (on_task, on_link) = (on_task.clone(), on_link.clone());
            let document = kit::markdown("held-controls", shown.borrow().clone())
                .start(ABOVE.len())
                .on_task_press(move |_, _, _| on_task.set(on_task.get() + 1))
                .on_target(move |_, _, _| on_link.set(on_link.get() + 1));
            if jump {
                document.jump_in(column).into_any_element()
            } else {
                document.into_any_element()
            }
        });
        const TASK: &str = "Open task: Shut the gate";
        for (name, other) in [(TASK, "Map"), ("Map", TASK)] {
            for case in [
                "new art",
                "new words",
                "the other control",
                "a key",
                "held long",
            ] {
                if case == "new art" {
                    // The paragraph above has no figure yet: its link is a link.
                    shell.update(|root, _, cx| {
                        crate::art::use_index(&root.ctx, std::sync::Arc::default());
                        cx.notify();
                    });
                    shell.settle();
                }
                let at = shell.bounds(name).expect(name).center();
                let before = (tasks.get(), links.get());
                shell.mouse(Down, at, none);
                match case {
                    "new words" => {
                        source.borrow_mut().push('X');
                        shell.update(|_, _, cx| cx.notify());
                    }
                    "new art" => {
                        let art = art.clone();
                        shell.update(|root, _, cx| {
                            crate::art::use_index(&root.ctx, art);
                            cx.notify();
                        });
                        shell.settle();
                    }
                    "held long" => shell.wait(std::time::Duration::from_millis(1500)),
                    "a key" => shell.press("escape"),
                    _ => {}
                }
                let release = if case == "the other control" {
                    shell.bounds(other).expect(other).center()
                } else {
                    at
                };
                shell.mouse(Up, release, none);
                let acted = (tasks.get() - before.0, links.get() - before.1);
                let wanted = match (name, case) {
                    (TASK, "held long" | "new art") => (1, 0),
                    ("Map", "held long" | "new art") => (0, 1),
                    _ => (0, 0),
                };
                assert_eq!(
                    acted, wanted,
                    "R1: {name} held, {case} (jump column: {jump})"
                );
            }
        }
    }
}

/// A figure opens full size on a press, and with Enter from the keyboard; Escape or Close
/// closes it.
#[test]
fn a_figure_opens_full_size() {
    let mut shell = Shell::new("markdown-figures", Seed::Empty);
    // A package with one image for a link, and its art index.
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("Figures")).unwrap();
    image::DynamicImage::new_rgb8(40, 20)
        .save(root.path().join("Figures/map.png"))
        .unwrap();
    std::fs::write(
        root.path().join(splat::content::art::ART_FILE),
        "```json\n{\"splat_art\":1,\"links\":{\"https://a/map.png\":\"Figures/map.png\"}}\n```\n",
    )
    .unwrap();
    let index = std::sync::Arc::new(splat::content::art::ArtIndex::load([root.path()]));
    shell.update(|root, _, _| crate::art::use_index(&root.ctx, index));
    // A dice link after the figure: a control under the viewer.
    let dice = crate::content::dice_text::RollLink::d20(
        crate::content::dice_text::D20::Check,
        6,
        "Strength",
    );
    let source = std::rc::Rc::new(std::cell::RefCell::new(format!(
        "*The keep* ([image](https://a/map.png))\n\n{} to lift the gate.\n",
        dice.markdown("+6")
    )));
    let note = source.clone();
    let first = source.borrow().clone();
    let pressed = Rc::new(std::cell::Cell::new(0));
    let observe = pressed.clone();
    let figure_probe = kit::markdown::SourceProbe::default();
    let probe = figure_probe.clone();
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |column| {
        let observe = observe.clone();
        kit::markdown("keep", note.borrow().clone())
            .source_probe(&probe)
            .on_press_source(move |at, _, _, _| {
                if at.is_some() {
                    observe.set(observe.get() + 1);
                }
            })
            .entry("The keep")
            .jump_in(column)
            .into_any_element()
    });
    let full = kit::markdown::FULL_SIZE;
    assert!(shell.bounds(full).is_none(), "the figure shows in place");
    // R7: a point on the figure is its source line's (a drag onto it reaches it).
    let figure = shell.bounds("The keep").expect("the figure");
    assert_eq!(
        figure_probe.at(figure.center()),
        Some(0),
        "a point on the figure gives its source line"
    );
    // R1: a press on the figure held across a change of the words opens nothing at its
    // release; a click opens it.
    use crate::gui::harness::MouseInput::{Down, Up};
    shell.mouse(Down, figure.center(), gpui::Modifiers::default());
    let before = source.borrow().clone();
    *source.borrow_mut() = format!("{before}\nOne more line.\n");
    shell.update(|_, _, cx| cx.notify());
    shell.settle();
    shell.mouse(Up, figure.center(), gpui::Modifiers::default());
    assert!(
        shell.bounds(full).is_none(),
        "R1: a figure held across a change of the words does not open"
    );
    *source.borrow_mut() = before;
    shell.update(|_, _, cx| cx.notify());
    shell.settle();
    shell.click("The keep");
    assert_eq!(pressed.get(), 0, "a figure press reports no source byte");
    let shown = shell
        .bounds(full)
        .expect("a press opens the figure full size");
    assert_eq!(
        (shown.size.width, shown.size.height),
        (px(40.0), px(20.0)),
        "a small picture keeps its own size"
    );
    shell.capture("markdown-figures__01-figure-full-size__1200x800");
    // The picture covers the note: its words are not seen while it is open.
    let seen = |shell: &mut Shell| {
        shell
            .texts()
            .iter()
            .any(|(words, _)| words.contains("to lift the gate"))
    };
    assert!(!seen(&mut shell), "the viewer covers the note's words");
    shell.press("escape");
    assert!(shell.bounds(full).is_none(), "Escape closes it");
    assert!(seen(&mut shell), "the note's words are seen again");
    // The press gave the figure the keyboard: Enter opens it, Close closes it.
    shell.press("enter");
    assert!(shell.bounds(full).is_some(), "Enter opens it");
    shell.click("Close");
    assert!(shell.bounds(full).is_none(), "Close closes it");
    // The keyboard went back to the figure: Enter opens it again. While it is open, Tab and
    // Shift+Tab stay inside it, and no control or key under it acts: Enter presses Close.
    shell.press("enter");
    assert!(
        shell.bounds(full).is_some(),
        "the figure has the keyboard again"
    );
    // Close has the keyboard as it opens: Enter at once closes it.
    shell.press("enter");
    assert!(shell.bounds(full).is_none(), "Close had the keyboard");
    shell.press("enter");
    assert!(shell.bounds(full).is_some());
    for key in [
        "tab",
        "tab",
        "tab",
        "shift-tab",
        "tab",
        "shift-tab",
        "shift-tab",
    ] {
        shell.press(key);
    }
    shell.press("ctrl-k");
    assert!(
        !shell.read(|root| root.app.lookup.open),
        "Ctrl+K does not open Lookup under the viewer"
    );
    shell.press("ctrl-j");
    assert!(
        !shell.read(|root| root.app.sessions.notes_open),
        "Ctrl+J does not open the notes under the viewer"
    );
    shell.press("enter");
    assert!(shell.bounds(full).is_none(), "Enter pressed Close");
    assert!(
        shell
            .read(|root| crate::rolls::plain::preview_words(&root.ctx, "The keep", &[&dice]))
            .is_none(),
        "the dice link under the viewer did not roll"
    );
    shell.press("enter");
    assert!(
        shell.bounds(full).is_some(),
        "after Close the figure has the keyboard again"
    );
    // Another layer gives the keyboard to something under the picture (the close prompt's Keep
    // editing gives it to a draft): the picture goes, so typing never reaches what it covers.
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    assert!(
        shell.bounds(full).is_none(),
        "the picture closes when the keyboard goes under it"
    );
    // Open again for the steps below.
    shell.click("The keep");
    assert!(shell.bounds(full).is_some());
    shell.press("escape");
    // The note reloads without its picture, its other words kept: the viewer closes, the new
    // words show, and Enter opens no picture.
    *source.borrow_mut() = format!(
        "The keep burned down.\n\n{} to lift the gate.\n",
        dice.markdown("+6")
    );
    shell.update(|_, _, cx| cx.notify());
    assert!(
        shell.bounds(full).is_none(),
        "the gone figure's viewer closes"
    );
    assert!(
        shell
            .texts()
            .iter()
            .any(|(words, _)| words == "The keep burned down."),
        "the note's new words show"
    );
    shell.press("enter");
    assert!(shell.bounds(full).is_none(), "Enter opens no picture");
    // A reader with no press handler and no written spacing.
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |column| {
        kit::markdown("keep-plain", first.clone())
            .entry("The keep")
            .jump_in(column)
            .into_any_element()
    });
    shell.click("The keep");
    assert!(
        shell.bounds(full).is_some(),
        "a plain reader's figure opens full size"
    );
    a_figure_opens_after_escape();
}

#[test]
fn a_dice_link_and_a_roll_table_roll() {
    let mut shell = Shell::new("markdown-links", Seed::World);
    with_index(&mut shell);
    let link = crate::content::dice_text::RollLink::d20(
        crate::content::dice_text::D20::Check,
        6,
        "Strength",
    );
    let source = format!(
        "{} to lift the gate.\n\n<!-- splat:rolls key=forced_trip dice=1d20 -->\n\n| d20 | Result |\n| --- | --- |\n| 1-5 | No connection. |\n| 6-10 | Rough arrival. |\n| 11-20 | Clean arrival. |\n",
        link.markdown("+6")
    );
    let pressed = Rc::new(std::cell::Cell::new(0));
    let observe = pressed.clone();
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |_| {
        let observe = observe.clone();
        kit::markdown("gate", source.clone())
            .on_press_source(move |at, _, _, _| {
                if at.is_some() {
                    observe.set(observe.get() + 1);
                }
            })
            .into_any_element()
    });
    shell.update(|root, _, _| crate::rolls::set_entry(&root.ctx, "Gate Mechanics"));
    press_words(&mut shell, "+6");
    let rolled = shell
        .read(|root| crate::rolls::plain::preview_words(&root.ctx, "Gate Mechanics", &[&link]));
    assert!(rolled.is_some(), "the dice link asked for its roll");
    assert!(
        shell
            .bounds(crate::gui::kit::markdown::ROLL_RESULT)
            .is_none()
    );
    shell.click("Roll 1d20");
    assert!(
        shell
            .bounds(crate::gui::kit::markdown::ROLL_RESULT)
            .is_some(),
        "the table's roll came back to this reader"
    );
    assert_eq!(pressed.get(), 0, "a roll control reports no source byte");
    shell.capture("markdown-links__08-roll-table-rolled__1200x800");
    // A reader with no press handler and no written spacing.
    let plain = format!("{} to lift the gate.", link.markdown("+6"));
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |_| {
        kit::markdown("gate-plain", plain.clone()).into_any_element()
    });
    shell.update(|root, _, _| crate::rolls::set_entry(&root.ctx, "Gate Plain"));
    press_words(&mut shell, "+6");
    let rolled =
        shell.read(|root| crate::rolls::plain::preview_words(&root.ctx, "Gate Plain", &[&link]));
    assert!(
        rolled.is_some(),
        "a plain reader's dice link asked for its roll"
    );
}

/// The wide table's sideways scroll, at the Library reader's widths (the Library's captures of
/// it are `library::tests::reader_tables_in_library`).
#[test]
fn reader_tables() {
    const TABLE: &str = "| Level | Proficiency Bonus | Features | Cantrips | Prepared Spells | 1st | 2nd | 3rd | 4th | 5th | 6th | 7th | 8th | 9th |\n\
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n\
| 5 | +3 | Memorize Spell | 4 | 9 | 4 | 3 | 2 | 0 | 0 | 0 | 0 | 0 | Ninth-slot |\n\n\
The table leaves this note readable.\n\n\
Read the row for your class level. A slot is spent when you cast a spell of that level or higher, and every slot comes back when you finish a Long Rest, so plan the hardest fights of the day around the slots you still have.\n";
    for (window, width, name, scrolls) in [
        (
            (1200.0, 800.0),
            500.0,
            "reader-tables__01-wide-table-in-library__1200x800",
            true,
        ),
        (
            (960.0, 640.0),
            380.0,
            "reader-tables__01-wide-table-in-library__960x640",
            true,
        ),
        (
            (1920.0, 1080.0),
            1100.0,
            "reader-tables__01-wide-table-in-library__1920x1080",
            false,
        ),
    ] {
        let mut shell = Shell::with_size(
            "reader-tables",
            Seed::Empty,
            gpui::size(px(window.0), px(window.1)),
        );
        // The note runs past the column, so a wheel step can move it down.
        let note = format!("{TABLE}{}", "More words below.\n\n".repeat(60));
        let column = show_scrolled(&mut shell, width, move |_| {
            kit::Markdown::new("table", note.clone())
                .wide_tables()
                .into_any_element()
        });
        assert_eq!(
            shell
                .bounds("More columns: scroll sideways or use Shift+wheel.")
                .is_some(),
            scrolls,
            "{name}: a table scrolls sideways only where it does not fit"
        );
        if !scrolls {
            continue;
        }
        // A plain wheel over the table moves down the note, and the table stays; Shift+wheel
        // (the platform sends it as a sideways step, with Shift held) moves the table sideways,
        // and the note stays.
        let cell = |shell: &mut Shell| {
            shell
                .texts()
                .into_iter()
                .find(|(words, _)| words == "Memorize Spell")
                .map(|(_, bounds)| bounds)
                .expect("a cell of the table's scrolled part")
        };
        let before = cell(&mut shell);
        shell.scroll(
            before.center(),
            gpui::ScrollDelta::Lines(gpui::point(0.0, -1.0)),
            gpui::Modifiers::default(),
        );
        shell.settle();
        let after = cell(&mut shell);
        let down = column.offset().y;
        assert!(down < px(0.0), "{name}: the wheel moves down the note");
        assert_eq!(after.left(), before.left(), "{name}: the table stays");
        shell.scroll(
            after.center(),
            gpui::ScrollDelta::Lines(gpui::point(-1.0, 0.0)),
            gpui::Modifiers::shift(),
        );
        shell.settle();
        assert!(
            cell(&mut shell).left() < after.left(),
            "{name}: Shift+wheel moves the table sideways"
        );
        assert_eq!(column.offset().y, down, "{name}: and the note stays");
        // At the table's end a Shift step stops there: it does not move down the note.
        shell.scroll(
            after.center(),
            gpui::ScrollDelta::Lines(gpui::point(-1000.0, 0.0)),
            gpui::Modifiers::shift(),
        );
        shell.settle();
        shell.scroll(
            after.center(),
            gpui::ScrollDelta::Lines(gpui::point(-1.0, 0.0)),
            gpui::Modifiers::shift(),
        );
        shell.settle();
        assert_eq!(
            column.offset().y,
            down,
            "{name}: the note stays at the table's end"
        );
    }
}

/// The note the typed-jump checks' documents are.
const NOTE_ID: uuid::Uuid = uuid::Uuid::from_u128(0x982);

// The pane the typed-jump checks' documents are drawn in: its jump lands only in them.
thread_local! {
    static PANE: std::cell::RefCell<kit::markdown::PaneJump<uuid::Uuid>> =
        std::cell::RefCell::default();
}

/// The test pane's side of its jump, for its documents (`Markdown::lands`).
fn pane_landing() -> kit::markdown::Landing {
    PANE.with(|pane| pane.borrow().landing().clone())
}

/// The test pane's navigation: heading `heading` of `NOTE_ID`, in the column `column`.
fn pane_ask(heading: &str, column: &gpui::ScrollHandle) {
    PANE.with(|pane| {
        pane.borrow_mut()
            .ask(NOTE_ID, NOTE_ID, Some(heading.to_owned()), column)
    });
}

/// The test pane's jump that is not over: its note and heading.
fn pane_pending() -> Option<(uuid::Uuid, String)> {
    PANE.with(|pane| pane.borrow().pending())
}

/// The test pane's jump's state, over or not.
fn pane_state() -> Option<kit::markdown::JumpState> {
    PANE.with(|pane| pane.borrow().state())
}

#[test]
fn a_typed_jump_scrolls_to_its_heading() {
    let mut shell = Shell::new("markdown-links", Seed::Empty);
    // The content index arrives from a thread, and a new index prepares a note again (its links
    // may resolve differently): wait for it, so the count below sees only the jump.
    with_index(&mut shell);
    // Every sixth line starts with a dice link: links far below the column's view.
    let line = |n: i64| {
        if n % 6 == 0 {
            let dice = crate::content::dice_text::RollLink::d20(
                crate::content::dice_text::D20::Check,
                n,
                "Strength",
            );
            format!("{} words on a line.\n\n", dice.markdown(&format!("+{n}")))
        } else {
            "Words on a line.\n\n".to_owned()
        }
    };
    // Issue 982: long enough that the heading's row is not built before the jump.
    let long = format!(
        "{}\n\n## Later that night\n\nThe end.\n\n{}",
        (0..200).map(line).collect::<String>(),
        "Words after the end.\n\n".repeat(40)
    );
    let scroll = show_scrolled(&mut shell, f32::from(READER_MEASURE), move |handle| {
        kit::markdown("long", long.clone())
            .document(NOTE_ID)
            .lands(&pane_landing())
            .jump_in(handle)
            .into_any_element()
    });
    assert_eq!(scroll.offset().y, px(0.0));
    // The heading's row: one row for each line before it.
    let heading_built = || {
        crate::gui::kit::markdown::LAST_PLACED.with(|last| {
            last.borrow()
                .as_ref()
                .is_some_and(|placed| placed.rows.iter().any(|(row, _, _)| *row == 200))
        })
    };
    assert!(
        !heading_built(),
        "the heading's row is not built before the jump"
    );
    let prepares = crate::gui::kit::markdown::PREPARES.with(std::cell::Cell::get);
    shell.update(|_, _, cx| {
        // A request names the heading by the one rule that names a link's heading
        // (`headings::LinkHeading`): a no-break space is a space, and case does not count.
        pane_ask("Later\u{a0}that NIGHT", &scroll);
        cx.notify();
    });
    shell.settle();
    assert!(
        scroll.offset().y < px(-200.0),
        "the column scrolled down to the heading: {:?}",
        scroll.offset()
    );
    let heading = shell
        .texts()
        .into_iter()
        .find(|(text, _)| text.contains("Later that night"))
        .map(|(_, bounds)| bounds)
        .expect("the heading is drawn after the jump");
    assert!(heading_built(), "the heading's row is row 200");
    assert!(
        (heading.top() - scroll.bounds().top()).abs() < px(1.0),
        "the heading is at the column's top: {heading:?} in {:?}",
        scroll.bounds()
    );
    // The jump and the scroll draw the note again; its links are not resolved again.
    assert_eq!(
        crate::gui::kit::markdown::PREPARES.with(std::cell::Cell::get),
        prepares,
        "a repaint of an unchanged note prepares it again"
    );
    // Tab from the top through the note's links, and back with Shift+Tab: each link that takes
    // the keyboard is brought into the column's view.
    scroll.set_offset(gpui::point(px(0.0), px(0.0)));
    shell.settle();
    let column = scroll.bounds();
    let focused = || {
        crate::gui::kit::probe::names()
            .into_iter()
            .find(|name| name.starts_with(kit::markdown::FOCUSED))
    };
    let mut reached = Vec::new();
    for key in std::iter::repeat_n("tab", 60).chain(std::iter::repeat_n("shift-tab", 6)) {
        shell.press(key);
        if let Some(name) = focused() {
            let link = shell.bounds(&name).expect("the focused link");
            assert!(
                link.top() >= column.top() && link.bottom() <= column.bottom(),
                "{name} is in view: {link:?} in {column:?}"
            );
            reached.push(name);
        }
        if reached.last().is_some_and(|name| name.ends_with("+54")) && key == "tab" {
            break;
        }
    }
    assert!(
        reached.iter().any(|name| name.ends_with("+54")),
        "Tab reached the last link: {reached:?}"
    );
    for _ in 0..3 {
        shell.press("shift-tab");
        let name = focused().expect("Shift+Tab stays on the note's links");
        let link = shell.bounds(&name).expect("the focused link");
        assert!(
            link.top() >= column.top() && link.bottom() <= column.bottom(),
            "{name} is in view going back"
        );
    }
    // Two headings with one name, the first before the part drawn (the Notes panel's window):
    // the jump reaches the second, the first the document draws.
    let source = format!(
        "## Camp\n\nAbove the window.\n\n{}## Camp\n\n{}",
        "On the trail.\n\n".repeat(90),
        "Rest.\n\n".repeat(90)
    );
    let start = Rc::new(std::cell::Cell::new(source.find("On the trail").unwrap()));
    let (from, words) = (start.clone(), source.clone());
    let scroll = show_scrolled(&mut shell, f32::from(READER_MEASURE), move |handle| {
        kit::markdown("camp", words.clone())
            .document(NOTE_ID)
            .lands(&pane_landing())
            .written()
            .start(from.get())
            .jump_in(handle)
            .into_any_element()
    });
    shell.update(|_, _, cx| {
        pane_ask("Camp", &scroll);
        cx.notify();
    });
    shell.settle();
    assert!(
        scroll.offset().y < px(-500.0),
        "the jump lands on the Camp in the drawn part: {:?}",
        scroll.offset().y
    );
    // The part drawn starts later (the window moved): the document's height is its drawn
    // rows' laid out afresh.
    start.set(source.rfind("## Camp").unwrap());
    kit::markdown::CHECK_EVERY_ROW.with(|check| check.set(true));
    shell.settle();
    let placed = kit::markdown::LAST_PLACED.with(|last| last.borrow().clone().unwrap());
    kit::markdown::CHECK_EVERY_ROW.with(|check| check.set(false));
    assert_eq!(
        placed.bounds.size.height,
        placed.fresh.unwrap(),
        "a later start keeps true heights"
    );
    a_jump_lands_on_the_heading_in_the_shown_source();
    an_ended_request_costs_a_quiet_frame_nothing();
    an_image_above_a_landed_jump_moves_its_heading();
    a_request_lives_through_incomplete_frames();
}

/// Issue 982: a long document builds only the rows near its view, and the rows that hold the
/// Tab stops the keyboard can reach next. Tab from the control before it reaches its first link,
/// far above the view; Tab goes on along links each more than a view apart; the link with the
/// keyboard stays when the DM scrolls it far away, and Tab goes on from it; Shift+Tab from the
/// control after it reaches its last link.
#[test]
fn tab_reaches_links_far_from_the_view() {
    use gpui::{InteractiveElement, StatefulInteractiveElement};
    let mut shell = Shell::new("markdown-far-tab", Seed::Empty);
    // The campaign's index first: the Tab presses below meet one preparation of the document.
    with_index(&mut shell);
    // A link every 60 lines, each more than a view (and a band of views) from the next; between
    // the first two, a roll table whose rows do not cover its dice: a warning, no Tab stop.
    let long: String = (0..240)
        .map(|n| {
            if n == 60 {
                "<!-- splat:rolls key=river dice=1d6 -->\n\n| d6 | Result |\n| --- | --- |\n| 1-5 | Rain |\n\n".to_owned()
            } else if n % 60 == 30 {
                format!("[Ford {n}](https://example.com/{n}) on a line.\n\n")
            } else {
                "Words on a line.\n\n".to_owned()
            }
        })
        .collect();
    let scroll = gpui::ScrollHandle::new();
    let column = scroll.clone();
    let preview: Preview = Rc::new(move |_, _, _| {
        div()
            .size_full()
            .bg(colors().page)
            .p(L)
            .flex()
            .flex_col()
            .gap(L)
            .child(kit::Button::secondary("before", "Before"))
            .child(crate::gui::kit::scroll::taking_asks(
                &column,
                div()
                    .id("reader-column")
                    .w(READER_MEASURE)
                    .h(px(400.0))
                    .overflow_y_scroll()
                    .track_scroll(&column)
                    .child(
                        kit::markdown("far", long.clone())
                            .jump_in(&column)
                            .into_any_element(),
                    ),
            ))
            .child(kit::Button::secondary("after", "After"))
            .into_any_element()
    });
    shell.update(|root, _, cx| {
        root.pages.reader.preview = Some(preview);
        cx.notify();
    });
    shell.settle();
    let focused = || {
        crate::gui::kit::probe::names()
            .into_iter()
            .find(|name| name.starts_with(kit::markdown::FOCUSED))
    };
    // Every placed row counted as holding a Tab stop built one (`TabRows` and the draw agree).
    let silent = || {
        crate::gui::kit::markdown::LAST_PLACED.with(|last| {
            let silent = last.borrow().as_ref().map(|placed| placed.silent.clone());
            assert_eq!(
                silent,
                Some(Vec::new()),
                "a row counted as holding a Tab stop built none"
            );
        })
    };
    let in_view = |shell: &mut Shell, name: &str| {
        silent();
        let column = scroll.bounds();
        let link = shell.bounds(name).expect("the focused link is drawn");
        assert!(
            link.top() >= column.top() && link.bottom() <= column.bottom(),
            "{name} is in view: {link:?} in {column:?}"
        );
    };
    // At the document's end: the first link is far above the view, a middle one is not built.
    scroll.set_offset(gpui::point(px(0.0), px(-100_000.0)));
    shell.settle();
    assert!(
        shell.bounds("Ford 90").is_none(),
        "a link row far from the view and from the keyboard is not built"
    );
    shell.click("Before");
    shell.press("tab");
    let first = focused().expect("Tab from the control before the document reached a link");
    assert_eq!(first, format!("{}Ford 30", kit::markdown::FOCUSED));
    in_view(&mut shell, &first);
    // Along links each more than a view apart, one press at a time.
    for name in ["Ford 90", "Ford 150"] {
        shell.press("tab");
        let now = focused().expect("Tab stays on the document's links");
        assert_eq!(now, format!("{}{name}", kit::markdown::FOCUSED));
        in_view(&mut shell, &now);
    }
    // The DM scrolls the link with the keyboard far out of view: it keeps the keyboard, and Tab
    // goes on from it.
    scroll.set_offset(gpui::point(px(0.0), px(0.0)));
    shell.settle();
    assert_eq!(
        focused(),
        Some(format!("{}Ford 150", kit::markdown::FOCUSED)),
        "the link keeps the keyboard out of view"
    );
    shell.press("tab");
    assert_eq!(
        focused(),
        Some(format!("{}Ford 210", kit::markdown::FOCUSED)),
        "Tab goes on from the link out of view"
    );
    // Shift+Tab from the control after the document reaches its last link.
    scroll.set_offset(gpui::point(px(0.0), px(0.0)));
    shell.settle();
    shell.click("After");
    shell.press("shift-tab");
    let last = focused().expect("Shift+Tab from the control after reached a link");
    assert_eq!(last, format!("{}Ford 210", kit::markdown::FOCUSED));
    in_view(&mut shell, &last);
    a_roll_table_warning_is_no_tab_stop();
    every_control_row_is_a_tab_row();
}

/// Issues 1018 and 1002: a control's keyboard, typed roll and roll result follow the control
/// through a change of the words or of the context, and go when the change rewrites the control.
/// Each case is a path one DM, an editor and a sync tool take: the box's own write; a new index
/// in one frame (the link keeps the keyboard and its ring, and Tab in that frame goes on from
/// it); a new index that turns a bold name before the focused link into a link; a sync that adds
/// words before the focused link; a sync that rewrites it; new art above a roll table with a
/// typed roll; words added above a rolled table; a sync that rewrites the table. And a control is
/// the same one only at a certain place with the same act (the review of #1018): a task inserted
/// above the focused one, the first of two tasks deleted, a third equal link beside the focused
/// one, a changed reference definition, and new art that turns the focused link into a figure
/// leave no control with the keyboard, so Space ticks no other box and Enter opens no other
/// target. The view's element ids are all distinct (two links on one line, one link over two).
#[test]
fn control_state_follows_its_control_through_a_change() {
    use std::cell::RefCell;
    let mut shell = Shell::new("markdown-follow", Seed::World);
    with_index(&mut shell);
    let art_root = tempfile::tempdir().unwrap();
    std::fs::create_dir(art_root.path().join("Figures")).unwrap();
    for figure in ["map", "plan"] {
        image::DynamicImage::new_rgb8(40, 20)
            .save(art_root.path().join(format!("Figures/{figure}.png")))
            .unwrap();
    }
    let art_of = |links: &str| {
        std::fs::write(
            art_root.path().join(splat::content::art::ART_FILE),
            format!("```json\n{{\"splat_art\":1,\"links\":{{{links}}}}}\n```\n"),
        )
        .unwrap();
        std::sync::Arc::new(splat::content::art::ArtIndex::load([art_root.path()]))
    };
    let map = r#""https://a/map.png":"Figures/map.png""#;
    let art = art_of(map);
    let more_art = art_of(&format!(r#"{map},"https://a/plan.png":"Figures/plan.png""#));
    // No art yet: the paragraph at the top is a link, not a figure.
    shell.update(|root, _, _| crate::art::use_index(&root.ctx, std::sync::Arc::default()));
    let source = Rc::new(RefCell::new(
        "*The keep* ([image](https://a/map.png))\n\n- [ ] Shut the gate\n\n\
         **Old Mirelock** waits by [Ford](https://example.com/ford) and [Mill](https://example.com/mill).\n\n\
         [The long road north runs past the old mill and the ferry landing, then on through the \
         reeds to the far grey hills where the beacon stands](https://example.com/road)\n\n\
         <!-- splat:rolls key=ferry_toll dice=1d20 -->\n\n| d20 | Toll |\n| --- | --- |\n\
         | 1-10 | One copper. |\n| 11-20 | One silver. |\n\n\
         See [the ferry][f] and *the plan* ([plan](https://a/plan.png)).\n\n\
         [f]: https://example.com/ferry\n"
            .to_owned(),
    ));
    let opened = Rc::new(RefCell::new(Vec::new()));
    let (shown, written, followed) = (source.clone(), source.clone(), opened.clone());
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |column| {
        let (written, followed) = (written.clone(), followed.clone());
        kit::markdown("follow", shown.borrow().clone())
            .jump_in(column)
            // The box writes its own byte, as the note editor does.
            .on_task_press(move |act, window, _| {
                let (at, mark) = (act.at(), if act.done() { " " } else { "x" });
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
    let rewrite = |shell: &mut Shell, change: &dyn Fn(&mut String)| {
        change(&mut source.borrow_mut());
        shell.update(|_, _, cx| cx.notify());
        shell.settle();
    };
    let ring = || {
        crate::gui::kit::probe::names()
            .into_iter()
            .find_map(|name| name.strip_prefix(kit::markdown::FOCUSED).map(str::to_owned))
    };
    let tab_to = |shell: &mut Shell, name: &str| {
        for _ in 0..40 {
            if ring().as_deref() == Some(name) {
                return;
            }
            shell.press("tab");
        }
        panic!("Tab reaches {name}: {:?}", crate::gui::kit::probe::names());
    };
    // One quiet frame makes each element id of the view once: two links on one line and the
    // two lines of a wrapped link have their own ids.
    kit::markdown::PART_IDS.with(|ids| ids.borrow_mut().clear());
    shell.update(|_, _, cx| cx.notify());
    let ids: Vec<String> = kit::markdown::PART_IDS.with(|ids| {
        ids.take()
            .into_iter()
            .map(|id| match id {
                gpui::ElementId::NamedChild(_, name) => name.to_string(),
                other => format!("{other:?}"),
            })
            .collect()
    });
    let links = |line: usize| {
        ids.iter()
            .filter(|id| id.starts_with("link-") && id.ends_with(&format!("-{line}")))
            .count()
    };
    assert!(
        links(0) >= 4 && links(1) >= 1,
        "the frame built every link's target, and a wrapped link's second line: {ids:?}"
    );
    // One notice can draw several frames: each starts with the view's rows.
    let frames = ids
        .split(|id| id == "rows")
        .filter(|frame| !frame.is_empty());
    for frame in frames {
        let distinct: std::collections::HashSet<_> = frame.iter().collect();
        assert_eq!(
            distinct.len(),
            frame.len(),
            "no two elements of the view share an id in one frame: {frame:?}"
        );
    }
    // The box's own write keeps its keyboard: Space works twice.
    tab_to(&mut shell, "image");
    shell.press("tab");
    shell.press("space");
    assert!(
        source.borrow().contains("- [x] Shut"),
        "Space ticked the box"
    );
    shell.press("space");
    assert!(
        source.borrow().contains("- [ ] Shut"),
        "the box kept the keyboard through its own write: Space took the tick back"
    );
    // A sync inserts a task above the focused box: which box is which is not certain from the
    // bytes, so no box keeps the keyboard, and Space ticks neither.
    let both = "- [ ] Pay the toll\n- [ ] Shut the gate\n";
    rewrite(&mut shell, &|words| {
        *words = words.replace("- [ ] Shut the gate\n", both);
    });
    shell.press("space");
    assert!(
        source.borrow().contains(both),
        "Space after a task inserted above ticks no box: {}",
        source.borrow()
    );
    // The second box takes the keyboard; a sync deletes the first: Space ticks neither.
    tab_to(&mut shell, "image");
    shell.press("tab");
    shell.press("tab");
    shell.press("space");
    assert!(
        source
            .borrow()
            .contains("- [ ] Pay the toll\n- [x] Shut the gate\n"),
        "Space ticked the second box"
    );
    shell.press("space");
    rewrite(&mut shell, &|words| {
        *words = words.replace("- [ ] Pay the toll\n", "");
    });
    shell.press("space");
    assert!(
        source.borrow().contains("\n- [ ] Shut the gate\n") && !source.borrow().contains("Pay"),
        "Space after the first task was deleted ticks no box: {}",
        source.borrow()
    );
    // A new index in one frame: the link keeps the keyboard and its ring in that frame, and a
    // Tab pressed in that frame goes on from it.
    tab_to(&mut shell, "Ford");
    shell.new_index_in_one_frame();
    assert_eq!(
        ring().as_deref(),
        Some("Ford"),
        "the link keeps the keyboard in the frame a new index lands in"
    );
    shell.press("tab");
    assert_eq!(ring().as_deref(), Some("Mill"), "Tab goes on from Ford");
    shell.press("shift-tab");
    assert_eq!(ring().as_deref(), Some("Ford"));
    // A new index turns the bold name before the focused link into a link.
    let mirelock = uuid::Uuid::from_u128(0x1018);
    shell.synced_change_of(
        "Old Mirelock.md",
        format!(
            "---\nsplat_schema: 2\nsplat_id: {mirelock}\nsplat_kind: world\nsplat_name: Old Mirelock\n\
             splat_world: {{type: npc, status: alive}}\n---\n\n# Old Mirelock\n\nThe ferryman.\n"
        )
        .as_bytes(),
        |root| {
            root.app.lookup.index().is_some_and(|index| {
                matches!(
                    index.resolve_link("Old Mirelock", None),
                    crate::world::Go::Item(..)
                )
            })
        },
    );
    shell.settle();
    assert!(
        crate::gui::kit::probe::names()
            .iter()
            .any(|name| name == "Old Mirelock"),
        "the bold name is a link now"
    );
    assert_eq!(
        ring().as_deref(),
        Some("Ford"),
        "a new link before the focused one leaves the keyboard on it"
    );
    shell.press("tab");
    assert_eq!(ring().as_deref(), Some("Mill"));
    // A sync adds words before the focused link: it keeps the keyboard, and Enter opens it.
    rewrite(&mut shell, &|words| {
        *words = words.replace("**Old Mirelock**", "At dusk **Old Mirelock**");
    });
    assert_eq!(
        ring().as_deref(),
        Some("Mill"),
        "words added before the focused link leave the keyboard on it"
    );
    shell.press("enter");
    assert_eq!(
        opened.borrow().last().map(String::as_str),
        Some("https://example.com/mill"),
        "Enter opens the focused link"
    );
    // A sync rewrites the focused link itself: it is another link, and nothing has the keyboard.
    rewrite(&mut shell, &|words| {
        *words = words.replace(
            "[Mill](https://example.com/mill)",
            "[Mill race](https://example.com/race)",
        );
    });
    assert_eq!(ring(), None, "a rewritten link does not keep the keyboard");
    let before = opened.borrow().len();
    shell.press("enter");
    assert_eq!(
        opened.borrow().len(),
        before,
        "Enter after the rewrite opens nothing"
    );
    // New art above a roll table with a typed roll: the figure takes the link's place, every
    // block after it moves, and the typed roll keeps its words and the keyboard.
    shell.scroll_into_view("Your roll for Ferry toll");
    shell.click("Your roll for Ferry toll");
    shell.type_text("7");
    shell.update(|root, _, cx| {
        crate::art::use_index(&root.ctx, art);
        cx.notify();
    });
    shell.settle();
    assert!(
        shell.bounds("image").is_none(),
        "the new art drew a figure in the link's place"
    );
    shell.press("enter");
    let result = || {
        crate::gui::kit::probe::names()
            .into_iter()
            .find(|name| name.starts_with(&format!("{}: ", kit::markdown::ROLL_RESULT)))
    };
    let rolled = result().expect("Enter rolled the typed roll");
    assert!(
        rolled.contains("7") && rolled.contains("One copper"),
        "the typed roll kept its words and the keyboard through new art: {rolled}"
    );
    // Words added above the table: the result stays with it.
    rewrite(&mut shell, &|words| {
        words.insert_str(0, "Rain all day.\n\n")
    });
    assert_eq!(result(), Some(rolled), "the result follows its table");
    // A sync rewrites the table: its result goes.
    rewrite(&mut shell, &|words| {
        *words = words.replace("One copper.", "Two coppers.");
    });
    assert_eq!(result(), None, "a rewritten table shows no old result");
    // A sync puts a third equal link beside the focused one: the change could lie on either side
    // of it, so it is not certainly the same link, and Enter opens nothing.
    tab_to(&mut shell, "Ford");
    rewrite(&mut shell, &|words| {
        *words = words.replace(
            "[Ford](https://example.com/ford)",
            "[Ford](https://example.com/ford) [Ford](https://example.com/ford)",
        );
    });
    assert_eq!(
        ring(),
        None,
        "an equal link beside it leaves no link with the keyboard"
    );
    let before = opened.borrow().len();
    shell.press("enter");
    assert_eq!(opened.borrow().len(), before, "Enter opens no link");
    // A sync changes the focused link's reference definition: its words are the same, its
    // target is not, so Enter does not open the new destination.
    tab_to(&mut shell, "the ferry");
    rewrite(&mut shell, &|words| {
        *words = words.replace("https://example.com/ferry", "https://example.com/barge");
    });
    assert_eq!(
        ring(),
        None,
        "a link with a new target does not keep the keyboard"
    );
    shell.press("enter");
    assert!(
        !opened.borrow().iter().any(|url| url.ends_with("barge")),
        "Enter does not open the new destination: {:?}",
        opened.borrow()
    );
    // New art turns the focused link into a figure: another control, so Enter opens nothing.
    tab_to(&mut shell, "plan");
    shell.update(|root, _, cx| {
        crate::art::use_index(&root.ctx, more_art);
        cx.notify();
    });
    shell.settle();
    assert!(shell.bounds("plan").is_none(), "the new art drew a figure");
    assert_eq!(ring(), None, "a link that became a figure leaves no ring");
    let before = opened.borrow().len();
    shell.press("enter");
    assert_eq!(opened.borrow().len(), before, "Enter opens nothing");
}

/// Issue 982: a long document builds only the rows near its view, yet a control keeps the
/// keyboard and a typed roll keeps its words when the DM scrolls its row far away. Tab reaches
/// the Roll button and Enter rolls it from far away; the typed roll takes letters from far away
/// and keeps them when its row is not built, and Enter then rolls the typed number.
#[test]
fn a_roll_table_keeps_the_keyboard_and_its_words_far_from_the_view() {
    use gpui::{InteractiveElement, StatefulInteractiveElement};
    let mut shell = Shell::new("markdown-far-roll", Seed::World);
    with_index(&mut shell);
    // Links at the top and the bottom, the roll table in the middle: only the keyboard keeps
    // its row built when the view is far from it.
    let source = format!(
        "[Ford](https://example.com/ford) at the top.\n\n{}<!-- splat:rolls key=far_ford dice=1d100 -->\n\n| d100 | Result |\n| --- | --- |\n| 1-50 | The ford is low. |\n| 51-100 | The ford is high. |\n\n{}[Mill](https://example.com/mill) at the bottom.\n",
        "Words on a line.\n\n".repeat(100),
        "Words on a line.\n\n".repeat(100)
    );
    let scroll = gpui::ScrollHandle::new();
    let column = scroll.clone();
    let preview: Preview = Rc::new(move |_, _, _| {
        div()
            .size_full()
            .bg(colors().page)
            .p(L)
            .flex()
            .flex_col()
            .gap(L)
            .child(kit::Button::secondary("before", "Before"))
            .child(crate::gui::kit::scroll::taking_asks(
                &column,
                div()
                    .id("reader-column")
                    .w(READER_MEASURE)
                    .h(px(400.0))
                    .overflow_y_scroll()
                    .track_scroll(&column)
                    .child(
                        kit::markdown("far-roll", source.clone())
                            .jump_in(&column)
                            .into_any_element(),
                    ),
            ))
            .into_any_element()
    });
    shell.update(|root, _, cx| {
        root.pages.reader.preview = Some(preview);
        cx.notify();
    });
    shell.settle();
    // The top of the document, far above the roll table; and the roll table in view.
    let far = |shell: &mut Shell| {
        scroll.set_offset(gpui::point(px(0.0), px(0.0)));
        shell.settle();
    };
    let near = |shell: &mut Shell| {
        scroll.set_offset(gpui::point(px(0.0), -scroll.max_offset().y / 2.0));
        shell.settle();
        shell.scroll_into_view("Your roll for Far ford");
    };
    let result = || {
        crate::gui::kit::probe::names()
            .into_iter()
            .find(|name| name.starts_with(&format!("{}: ", crate::gui::kit::markdown::ROLL_RESULT)))
    };
    // The Roll button keeps the keyboard far away: Tab to the top link, Tab to Roll.
    shell.click("Before");
    shell.press("tab");
    shell.press("tab");
    far(&mut shell);
    shell.press("enter");
    assert!(result().is_some(), "Enter rolled the table from far away");
    // The typed roll keeps the keyboard and its words.
    near(&mut shell);
    shell.click("Your roll for Far ford");
    shell.type_text("7");
    far(&mut shell);
    shell.type_text("3");
    near(&mut shell);
    shell.click("Before");
    far(&mut shell);
    near(&mut shell);
    shell.click("Your roll for Far ford");
    shell.press("end");
    shell.press("enter");
    let rolled = result().expect("Enter rolled the typed number");
    assert!(
        rolled.contains("high"),
        "the typed 73 kept both its letters: {rolled}"
    );
}

/// Issue 982: a figure written far from the view loads there, and the document's height holds
/// its image before the DM's view reaches it. The figure the viewer shows keeps its row built
/// while the DM's view goes far from it, so the keyboard goes back to the figure when the viewer
/// closes.
#[test]
fn an_open_figure_keeps_its_row_far_from_the_view() {
    use kit::markdown::{CHECK_EVERY_ROW, LAST_PLACED};
    let mut shell = Shell::new("markdown-far-figure", Seed::Empty);
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("Figures")).unwrap();
    image::DynamicImage::new_rgb8(300, 160)
        .save(root.path().join("Figures/map.png"))
        .unwrap();
    std::fs::write(
        root.path().join(splat::content::art::ART_FILE),
        "```json\n{\"splat_art\":1,\"links\":{\"https://a/map.png\":\"Figures/map.png\"}}\n```\n",
    )
    .unwrap();
    let index = std::sync::Arc::new(splat::content::art::ArtIndex::load([root.path()]));
    shell.update(|root, _, _| crate::art::use_index(&root.ctx, index));
    // Tab stops at the top and the bottom, the figure in the middle.
    let source = format!(
        "[Ford](https://example.com/ford) at the top.\n\n{}*The keep* ([image](https://a/map.png))\n\n{}[Mill](https://example.com/mill) at the bottom.\n",
        "Words on a line.\n\n".repeat(100),
        "Words on a line.\n\n".repeat(100)
    );
    // First without the figure; then it is written, far below the view.
    let current = Rc::new(std::cell::RefCell::new(
        source.replace("*The keep* ([image](https://a/map.png))", "A line."),
    ));
    let read = current.clone();
    let scroll = show_scrolled(&mut shell, f32::from(READER_MEASURE), move |column| {
        kit::markdown("far-keep", read.borrow().clone())
            .entry("The keep")
            .jump_in(column)
            .into_any_element()
    });
    *current.borrow_mut() = source;
    shell.settle();
    CHECK_EVERY_ROW.with(|check| check.set(true));
    shell.settle();
    let placed = LAST_PLACED.with(|last| last.borrow().clone().unwrap());
    CHECK_EVERY_ROW.with(|check| check.set(false));
    assert_eq!(
        placed.bounds.size.height,
        placed.fresh.unwrap(),
        "the document's height holds the far figure's image"
    );
    let range = scroll.max_offset().y;
    let full = kit::markdown::FULL_SIZE;
    // The figure is halfway down: its row is built once the view is there, at the height the
    // document gave it.
    scroll.set_offset(gpui::point(px(0.0), -scroll.max_offset().y / 2.0));
    shell.settle();
    assert_eq!(
        scroll.max_offset().y,
        range,
        "the view's arrival at the figure changes no height"
    );
    shell.scroll_into_view("The keep");
    shell.click("The keep");
    assert!(shell.bounds(full).is_some(), "a press opens the figure");
    scroll.set_offset(gpui::point(px(0.0), px(0.0)));
    shell.settle();
    assert!(
        shell.bounds(full).is_some(),
        "the viewer stays open while the view is far from its figure"
    );
    shell.press("escape");
    assert!(shell.bounds(full).is_none(), "Escape closes it");
    shell.press("enter");
    assert!(
        shell.bounds(full).is_some(),
        "the figure has the keyboard again, far from the view"
    );
    a_far_figure_is_measured_before_the_first_visit();
    a_shared_figure_and_a_table_keep_their_heights();
}

/// One placement for all of an entry's sections (issue 1003): the plain sections that follow one
/// another are one document with their headings in it, so there is one first and one last
/// Tab-stop row for the whole entry, and a quiet frame lays out as many rows at 180 sections as
/// at 60: the rows near the view.
#[test]
fn a_quiet_sectioned_entry_lays_out_the_rows_near_the_view() {
    use super::entry::{EntryView, Source};
    use crate::library::view::NoLinks;
    use std::cell::Cell;
    let mut shell = Shell::new("markdown-sectioned-cost", Seed::Empty);
    with_index(&mut shell);
    let mut samples = Vec::new();
    for count in [60usize, 180] {
        let body: String = (0..count).map(|n| format!(
            "## Room {n}\n\nA room on the way to [the ford {n}](https://example.com/ford).\n\n"
        )).collect();
        let words = crate::design::memo::Revised::new(()).revision();
        show_scrolled(&mut shell, f32::from(READER_MEASURE), move |column| {
            EntryView::of_words(
                "rooms",
                words,
                ("Rooms", None, &body),
                Source::default(),
                Rc::new(NoLinks),
            )
            .jump_in(column)
            .into_any_element()
        });
        let words = |shell: &mut Shell, frames| {
            let before = kit::markdown::LAYOUTS.with(Cell::get);
            shell.frame_cost(frames);
            kit::markdown::LAYOUTS.with(Cell::get) - before
        };
        samples.push(words(&mut shell, 2) - words(&mut shell, 1));
    }
    assert!(
        samples[0] == samples[1] && samples[1] < 60,
        "a quiet frame of a sectioned entry lays out the rows near the view, as many at 180 \
         sections as at 60 (issue 1003): {samples:?}"
    );
}

/// A roll table's warning has no control: Tab goes from the link before it to the link after it.
fn a_roll_table_warning_is_no_tab_stop() {
    use gpui::{InteractiveElement, StatefulInteractiveElement};
    let mut shell = Shell::new("markdown-far-tab", Seed::Empty);
    // The campaign's index first: the Tab presses below meet one preparation of the document.
    with_index(&mut shell);
    // A link every 60 lines, each more than a view (and a band of views) from the next.
    let long: String = (0..240)
        .map(|n| {
            if n == 60 {
                "<!-- splat:rolls key=river dice=1d6 -->\n\n| d6 | Result |\n| --- | --- |\n| 1-5 | Rain |\n\n".to_owned()
            } else if n % 60 == 30 {
                format!("[Ford {n}](https://example.com/{n}) on a line.\n\n")
            } else {
                "Words on a line.\n\n".to_owned()
            }
        })
        .collect();
    let scroll = gpui::ScrollHandle::new();
    let column = scroll.clone();
    let preview: Preview = Rc::new(move |_, _, _| {
        div()
            .size_full()
            .bg(colors().page)
            .p(L)
            .flex()
            .flex_col()
            .gap(L)
            .child(kit::Button::secondary("before", "Before"))
            .child(crate::gui::kit::scroll::taking_asks(
                &column,
                div()
                    .id("reader-column")
                    .w(READER_MEASURE)
                    .h(px(400.0))
                    .overflow_y_scroll()
                    .track_scroll(&column)
                    .child(
                        kit::markdown("far", long.clone())
                            .jump_in(&column)
                            .into_any_element(),
                    ),
            ))
            .child(kit::Button::secondary("after", "After"))
            .into_any_element()
    });
    shell.update(|root, _, cx| {
        root.pages.reader.preview = Some(preview);
        cx.notify();
    });
    shell.settle();
    let focused = || {
        crate::gui::kit::probe::names()
            .into_iter()
            .find(|name| name.starts_with(kit::markdown::FOCUSED))
    };
    let in_view = |shell: &mut Shell, name: &str| {
        let column = scroll.bounds();
        let link = shell.bounds(name).expect("the focused link is drawn");
        assert!(
            link.top() >= column.top() && link.bottom() <= column.bottom(),
            "{name} is in view: {link:?} in {column:?}"
        );
    };
    // At the document's end: the first link is far above the view, a middle one is not built.
    scroll.set_offset(gpui::point(px(0.0), px(-100_000.0)));
    shell.settle();
    shell.click("Before");
    shell.press("tab");
    let first = focused().expect("Tab from the control before the document reached a link");
    assert_eq!(first, format!("{}Ford 30", kit::markdown::FOCUSED));
    in_view(&mut shell, &first);
    shell.press("tab");
    assert_eq!(
        focused(),
        Some(format!("{}Ford 90", kit::markdown::FOCUSED)),
        "the warning has no focusable control"
    );
}

/// A figure far from the view counts at its loaded height before the DM scrolls to it.
fn a_far_figure_is_measured_before_the_first_visit() {
    let mut shell = Shell::new("markdown-far-figure", Seed::Empty);
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("Figures")).unwrap();
    image::DynamicImage::new_rgb8(300, 160)
        .save(root.path().join("Figures/map.png"))
        .unwrap();
    std::fs::write(
        root.path().join(splat::content::art::ART_FILE),
        "```json\n{\"splat_art\":1,\"links\":{\"https://a/map.png\":\"Figures/map.png\"}}\n```\n",
    )
    .unwrap();
    let index = std::sync::Arc::new(splat::content::art::ArtIndex::load([root.path()]));
    shell.update(|root, _, _| crate::art::use_index(&root.ctx, index));
    // Tab stops at the top and the bottom, the figure in the middle.
    let source = format!(
        "[Ford](https://example.com/ford) at the top.\n\n{}*The keep* ([image](https://a/map.png))\n\n{}[Mill](https://example.com/mill) at the bottom.\n",
        "Words on a line.\n\n".repeat(100),
        "Words on a line.\n\n".repeat(100)
    );
    let initial = source.replace("*The keep* ([image](https://a/map.png))", "A line.");
    let current = Rc::new(std::cell::RefCell::new(initial));
    let read = current.clone();
    let scroll = show_scrolled(&mut shell, f32::from(READER_MEASURE), move |column| {
        kit::markdown("far-keep", read.borrow().clone())
            .entry("The keep")
            .jump_in(column)
            .into_any_element()
    });

    *current.borrow_mut() = source;
    shell.settle();
    kit::markdown::CHECK_EVERY_ROW.with(|check| check.set(true));
    shell.settle();
    let initial = kit::markdown::LAST_PLACED.with(|report| report.borrow().clone().unwrap());
    let before = scroll.max_offset().y;
    eprintln!(
        "settled image height before visiting: {:?}, fresh {:?}",
        initial.bounds.size.height, initial.fresh
    );
    scroll.set_offset(gpui::point(px(0.0), -before / 2.0));
    shell.settle();
    let after = scroll.max_offset().y;
    eprintln!("image scroll range before and after visiting: {before:?} and {after:?}");
    kit::markdown::CHECK_EVERY_ROW.with(|check| check.set(true));
    shell.settle();
    let placed = kit::markdown::LAST_PLACED.with(|report| report.borrow().clone().unwrap());
    kit::markdown::CHECK_EVERY_ROW.with(|check| check.set(false));
    let fresh = placed.fresh.unwrap();
    assert_eq!(placed.bounds.size.height, fresh, "figure after visiting");
    assert_eq!(
        (initial.bounds.size.height, before),
        (initial.fresh.unwrap(), after),
        "the document must include the loaded image before the first visit"
    );
}

/// Of two headings with one name, a jump lands on the first one from the window's start on.
fn a_jump_lands_on_the_heading_in_the_shown_source() {
    let mut shell = Shell::new("markdown-repeated-heading", Seed::Empty);
    with_index(&mut shell);
    let source = format!(
        "## Camp\n\nAbove window.\n\n{}## Camp\n\n{}",
        "On the trail.\n\n".repeat(90),
        "Rest.\n\n".repeat(90)
    );
    let start = source.find("On the trail").unwrap();
    let scroll = show_scrolled(&mut shell, f32::from(READER_MEASURE), move |handle| {
        kit::markdown("camp", source.clone())
            .document(NOTE_ID)
            .lands(&pane_landing())
            .written()
            .start(start)
            .jump_in(handle)
            .into_any_element()
    });
    shell.update(|_, _, cx| {
        pane_ask("Camp", &scroll);
        cx.notify();
    });
    assert!(
        scroll.offset().y < px(-500.0),
        "must land on Camp in the shown source; offset {:?}",
        scroll.offset().y
    );
}

/// The heights follow a change of the display's scale.
fn the_heights_follow_the_display_scale() {
    use crate::gui::kit::markdown::{CHECK_EVERY_ROW, LAST_PLACED};
    let mut shell = Shell::new("markdown-scale", Seed::Empty);
    with_index(&mut shell);
    let source = "## Camp on the road\n\nThe horses stop by the ford.\n\n".repeat(200);
    show_scrolled(&mut shell, 400.0, move |handle| {
        kit::markdown("scale", source.clone())
            .jump_in(handle)
            .into_any_element()
    });
    CHECK_EVERY_ROW.with(|x| x.set(true));
    for scale in [1.0_f32, 1.25, 1.5, 2.0] {
        shell.update(|_, window, _| window.set_scale_factor(scale));
        shell.settle();
        let p = LAST_PLACED.with(|x| x.borrow().clone().unwrap());
        let fresh = p.fresh.unwrap();
        eprintln!(
            "scale {scale}: document {:?}, fresh {fresh:?}",
            p.bounds.size.height
        );
        assert!(
            (p.bounds.size.height - fresh).abs() < px(2.0),
            "scale {scale} settled height"
        );
    }
    CHECK_EVERY_ROW.with(|x| x.set(false));
}

/// Rows carried over a change to one block (a list, a link reference, a quote, a table, a
/// heading, a task) and over a new window start keep true heights.
fn kept_heights_carry_over_block_changes() {
    use crate::gui::kit::markdown::{CHECK_EVERY_ROW, LAST_PLACED};
    let mut shell = Shell::new("markdown-carry", Seed::Empty);
    with_index(&mut shell);
    let chunk = "A line on the trail.\n\n".repeat(60);
    let body = format!(
        "{chunk}## Arrival\n\n1. **First**\n2. [The mill][mill]\n\n> Words by the ford.\n\n| Path | Water |\n| --- | --- |\n| Short | Deep |\n\n- [ ] Open\n\n{chunk}[mill]: https://example.com/mill\n"
    );
    let state = Rc::new(std::cell::RefCell::new(body.clone()));
    let start = Rc::new(std::cell::Cell::new(0));
    let (read, from) = (state.clone(), start.clone());
    show_scrolled(&mut shell, 405.0, move |handle| {
        kit::markdown("carry", read.borrow().clone())
            .start(from.get())
            .written()
            .jump_in(handle)
            .on_task_press(|_, _, _| {})
            .into_any_element()
    });
    CHECK_EVERY_ROW.with(|x| x.set(true));
    for (old, new) in [
        ("1. **First**", "1. Inserted\n2. **First**"),
        (
            "[mill]: https://example.com/mill",
            "[elsewhere]: https://example.com/mill",
        ),
        ("> Words by", "Words by"),
        ("| --- | --- |", "no delimiter"),
        ("## Arrival", "### Arrival"),
        ("[ ] Open", "[x] Open"),
    ] {
        let next = state.borrow().replace(old, new);
        *state.borrow_mut() = next;
        shell.settle();
        let p = LAST_PLACED.with(|x| x.borrow().clone().unwrap());
        assert_eq!(p.bounds.size.height, p.fresh.unwrap(), "changed {old}");
    }
    start.set(state.borrow().find("### Arrival").unwrap());
    shell.settle();
    let p = LAST_PLACED.with(|x| x.borrow().clone().unwrap());
    assert_eq!(
        p.bounds.size.height,
        p.fresh.unwrap(),
        "changed window start"
    );
    CHECK_EVERY_ROW.with(|x| x.set(false));
}

/// A request whose heading the Reader does not draw ends with the note's complete frame, so a
/// quiet frame then looks at no heading, also with thousands of headings of that name.
fn an_ended_request_costs_a_quiet_frame_nothing() {
    let mut shell = Shell::new("markdown-repeated-heading", Seed::Empty);
    with_index(&mut shell);
    let mut visits = Vec::new();
    for repeats in [1000, 3000] {
        // Every Camp is above the window's start, so the Reader draws none.
        let body = format!(
            "{}{}",
            "### Camp\n\n".repeat(repeats),
            "A long night.\n\n".repeat(repeats * 6)
        );
        let first = body.find("A long night.").unwrap();
        let body: gpui::SharedString = body.into();
        let scroll = show_scrolled(&mut shell, 420., move |handle| {
            kit::markdown("cost-check", body.clone())
                .document(NOTE_ID)
                .lands(&pane_landing())
                .written()
                .start(first)
                .jump_in(handle)
                .into_any_element()
        });
        for heading in ["Camp", "No such heading"] {
            shell.update(|_, _, cx| {
                pane_ask(heading, &scroll);
                cx.notify();
            });
            shell.settle();
            assert_eq!(
                pane_pending(),
                None,
                "{heading}: the request ended with the note's complete frame"
            );
            assert_eq!(scroll.offset().y, px(0.), "{heading}: nothing moved");
            kit::markdown::HEADING_VISITS.with(|n| n.set(0));
            shell.frame_cost(2);
            visits.push(kit::markdown::HEADING_VISITS.with(|n| n.get()));
        }
    }
    assert_eq!(
        visits, [0; 4],
        "a quiet frame after the request ended looks at no heading"
    );
}

/// A figure the viewer closed with Escape keeps the keyboard, and Enter opens it again.
fn a_figure_opens_after_escape() {
    let mut shell = Shell::new("markdown-far-figure", Seed::Empty);
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("Figures")).unwrap();
    image::DynamicImage::new_rgb8(300, 160)
        .save(root.path().join("Figures/map.png"))
        .unwrap();
    std::fs::write(
        root.path().join(splat::content::art::ART_FILE),
        "```json\n{\"splat_art\":1,\"links\":{\"https://a/map.png\":\"Figures/map.png\"}}\n```\n",
    )
    .unwrap();
    let index = std::sync::Arc::new(splat::content::art::ArtIndex::load([root.path()]));
    shell.update(|root, _, _| crate::art::use_index(&root.ctx, index));

    show_scrolled(&mut shell, 420., |handle| {
        kit::markdown("ring-check","[Ford](https://example.com/ford)\n\n*The keep* ([image](https://a/map.png))\n\n[Mill](https://example.com/mill)\n\n")
        .entry("The keep").jump_in(handle).into_any_element()
    });
    shell.click("The keep");
    shell.press("escape");
    shell.press("enter");
    assert!(shell.bounds(kit::markdown::FULL_SIZE).is_some());
}

/// Two figures of one image and a table keep their laid-out heights at two widths, with the
/// image loaded and failed, and a failed figure stays a Tab stop.
fn a_shared_figure_and_a_table_keep_their_heights() {
    let mut shell = Shell::new("markdown-far-figure", Seed::Empty);
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("Figures")).unwrap();
    image::DynamicImage::new_rgb8(300, 160)
        .save(root.path().join("Figures/map.png"))
        .unwrap();
    std::fs::write(
        root.path().join(splat::content::art::ART_FILE),
        "```json\n{\"splat_art\":1,\"links\":{\"https://a/map.png\":\"Figures/map.png\"}}\n```\n",
    )
    .unwrap();
    let index = std::sync::Arc::new(splat::content::art::ArtIndex::load([root.path()]));
    shell.update(|root, _, _| crate::art::use_index(&root.ctx, index));

    let image_path = root.path().join("Figures/map.png");
    let map = "*The keep* ([image](https://a/map.png))";
    let para = "Words on the road.\n\n".repeat(90);
    let mut source = format!(
        "[Ford](https://example.com/ford)\n\n{para}{map}\n\n{para}{map}\n\n{para}| A | B |\n|---|---|\n| A long stretch of road by the keep | Rain |\n\n{para}[Mill](https://example.com/mill)"
    );
    for file_ok in [true, false] {
        if !file_ok {
            std::fs::write(&image_path, b"invalid PNG").unwrap();
            let resource = gpui::Resource::Path(image_path.as_path().into());
            shell.update(|_, _, cx| cx.remove_asset::<gpui::ImgResourceLoader>(&resource));
        }
        source.push('\n');
        for width in [570., 205.] {
            let body: gpui::SharedString = source.clone().into();
            let scroll = show_scrolled(&mut shell, width, move |handle| {
                kit::markdown("table-and-two-figures", body.clone())
                    .entry("The keep")
                    .jump_in(handle)
                    .into_any_element()
            });
            kit::markdown::CHECK_EVERY_ROW.with(|check| check.set(true));
            for part in [0., 0.25, 0.5, 0.75, 1.] {
                scroll.set_offset(gpui::point(px(0.), -scroll.max_offset().y * part));
                shell.settle();
                let r = kit::markdown::LAST_PLACED.with(|r| r.borrow().clone().unwrap());
                assert_eq!(
                    r.bounds.size.height,
                    r.fresh.unwrap(),
                    "shared image, loaded={file_ok} width={width}, fraction={part}"
                );
                assert!(
                    r.silent.is_empty(),
                    "a drawn figure stays focusable even after failure"
                );
            }
            kit::markdown::CHECK_EVERY_ROW.with(|check| check.set(false));
        }
    }
}

/// A jump lands while an image above the heading is still loading, and waits for it
/// (`JumpState::Waiting`): when the image gets its size, the heading is back at the column's top,
/// and the jump is over (`Landed`). The DM's own scroll always wins: a scroll in the column while
/// the jump waits ends it (`Ended(Scrolled)`), and the image then moves nothing back. A heading
/// near the note's end cannot reach the top: the column stops at its end, and the layout's stop
/// is not the DM's scroll.
fn an_image_above_a_landed_jump_moves_its_heading() {
    for (dm_scrolls, near_end) in [(false, false), (true, false), (false, true)] {
        let mut shell = Shell::new("markdown-far-figure", Seed::Empty);
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("Figures")).unwrap();
        image::DynamicImage::new_rgb8(300, 160)
            .save(root.path().join("Figures/map.png"))
            .unwrap();
        std::fs::write(
            root.path().join(splat::content::art::ART_FILE),
            "```json\n{\"splat_art\":1,\"links\":{\"https://a/map.png\":\"Figures/map.png\"}}\n```\n",
        )
        .unwrap();
        let index = std::sync::Arc::new(splat::content::art::ArtIndex::load([root.path()]));
        shell.update(|root, _, _| crate::art::use_index(&root.ctx, index));

        let filler = "Trail conditions.\n\n".repeat(70);
        let after = if near_end {
            "Trail conditions.\n\n".repeat(3)
        } else {
            filler.clone()
        };
        let body = format!(
            "{filler}*The keep* ([image](https://a/map.png))\n\n{filler}### Ford\n\n{after}"
        );
        let current = Rc::new(std::cell::RefCell::new(gpui::SharedString::new_static(
            "Before",
        )));
        let read = current.clone();
        let scroll = show_scrolled(&mut shell, 420., move |handle| {
            kit::markdown("delayed-figure", read.borrow().clone())
                .document(NOTE_ID)
                .lands(&pane_landing())
                .jump_in(handle)
                .into_any_element()
        });
        *current.borrow_mut() = body.into();
        shell.draw_before_delivery(|_, cx| {
            pane_ask("Ford", &scroll);
            cx.notify();
        });
        let early = scroll.offset().y;
        assert!(
            early < px(-500.),
            "the jump landed before the image: {early:?}"
        );
        assert!(
            matches!(pane_state(), Some(kit::markdown::JumpState::Waiting { .. })),
            "the jump waits for the image above its heading (near the end: {near_end}): {:?}",
            pane_state()
        );
        // A redraw while the image loads sums no rows: the image's row keeps the height it
        // has this frame, and the tops made with it stay until a height changes.
        let summed = || kit::markdown::ROWS_SUMMED.with(std::cell::Cell::get);
        let before = summed();
        shell.draw_before_delivery(|_, cx| cx.notify());
        assert_eq!(
            summed() - before,
            0,
            "a redraw while the image loads sums no rows (near the end: {near_end})"
        );
        if dm_scrolls {
            // The DM's own scroll while the jump waits.
            scroll.set_offset(gpui::point(px(0.), early + px(100.)));
        }
        shell.settle();
        let heading = shell
            .texts()
            .into_iter()
            .find(|(s, _)| s == "Ford")
            .map(|(_, b)| b.top() - scroll.bounds().top());
        if dm_scrolls {
            assert_eq!(
                (scroll.offset().y, pane_state()),
                (
                    early + px(100.),
                    Some(kit::markdown::JumpState::Ended(
                        kit::markdown::Ended::Scrolled
                    ))
                ),
                "the DM's scroll wins: the jump ended, and the image moved nothing back"
            );
        } else if near_end {
            let view = scroll.bounds().size.height;
            assert_eq!(
                (scroll.offset().y, pane_state()),
                (
                    -scroll.max_offset().y,
                    Some(kit::markdown::JumpState::Landed)
                ),
                "a heading near the end: the column is at its end, and the jump landed"
            );
            assert!(
                heading.is_some_and(|y| y > px(1.) && y < view),
                "a heading near the end is in view, below the top: {heading:?}"
            );
        } else {
            assert!(
                heading.is_some_and(|y| y.abs() < px(1.)),
                "with the image's size known the heading is at the view's top: {heading:?}"
            );
            assert_eq!(
                pane_state(),
                Some(kit::markdown::JumpState::Landed),
                "the jump landed with every size above its heading known"
            );
        }
    }
}

/// Each placed row that builds a Tab stop is a Tab row, and each Tab row builds one, with and
/// without tasks and links.
fn every_control_row_is_a_tab_row() {
    let mut shell = Shell::new("markdown-stops", Seed::Campaign);
    with_index(&mut shell);
    let die = crate::content::dice_text::RollLink::d20(
        crate::content::dice_text::D20::Check,
        6,
        "Strength",
    );
    let entry_id = uuid::Uuid::from_u128(8888);
    let body = format!(
        "Lost [[Nonexistent ford]].\n\n- [ ] Read the rule\n\n[Entry]({}{entry_id})\n\n{} to lift the gate.\n\n{}",
        "splat-note:",
        die.markdown("+6"),
        "[Ford](https://example.com/ford)\n\n".repeat(40)
    );
    for tasks in [true, false] {
        for linked in [true, false] {
            let body: gpui::SharedString = body.clone().into();
            show_scrolled(&mut shell, 420., move |handle| {
                let mut m = kit::markdown("mixed-control-stops", body.clone()).written();
                if tasks {
                    m = m.on_task_press(|_, _, _| {});
                }
                if linked {
                    m = m.jump_in(handle);
                }
                m.into_any_element()
            });
            let report = kit::markdown::LAST_PLACED.with(|last| last.borrow().clone().unwrap());
            assert!(!report.rows.is_empty());
            assert_eq!(
                (report.silent, report.unlisted),
                (vec![], vec![]),
                "both stop sets: linked={linked}, tasks={tasks}"
            );
        }
    }
}

/// A long note of prose and tables at a fractional scale is as tall as its rows.
fn a_long_scaled_note_of_tables_keeps_its_height() {
    use kit::markdown::{CHECK_EVERY_ROW, LAST_PLACED};
    let mut shell = Shell::new("markdown-scale", Seed::Empty);
    with_index(&mut shell);
    let para =
        "A party of six approaches the gate before the sun sets. Some words more for the wrap.\n\n";
    let body: gpui::SharedString = (0..3200)
        .map(|n| {
            if n % 55 == 0 {
                "| Night | Guard |\n| --- | --- |\n| First watch | Rain |\n\n"
            } else {
                para
            }
        })
        .collect::<String>()
        .into();
    let scroll = show_scrolled(&mut shell, 423., move |h| {
        kit::markdown("big-scale", body.clone())
            .jump_in(h)
            .into_any_element()
    });
    for scale in [1.25, 1.5] {
        shell.update(|_, window, _| window.set_scale_factor(scale));
        for part in [0., 0.5, 1.] {
            scroll.set_offset(gpui::point(px(0.), -scroll.max_offset().y * part));
            CHECK_EVERY_ROW.with(|v| v.set(true));
            shell.settle();
            CHECK_EVERY_ROW.with(|v| v.set(false));
            let r = LAST_PLACED.with(|r| r.borrow().clone().unwrap());
            let fresh = r.fresh.unwrap();
            eprintln!(
                "large scaled document {scale}/{part}: {:?} vs {fresh:?}",
                r.bounds.size.height
            );
            assert!(
                (r.bounds.size.height - fresh).abs() < px(0.5),
                "large note must match the sum after settling"
            );
        }
    }
}

#[test]
fn placed_rows_keep_their_laid_out_heights() {
    the_heights_follow_the_display_scale();
    kept_heights_carry_over_block_changes();
    a_long_scaled_note_of_tables_keeps_its_height();
}

/// A note shown for the first time in a column whose width settles over three frames, with a
/// table that gets its width only after the first: its first frames are not complete, and the
/// request for a far heading lives through them and lands.
fn a_request_lives_through_incomplete_frames() {
    use gpui::{InteractiveElement, StatefulInteractiveElement};
    let mut shell = Shell::new("markdown-repeated-heading", Seed::Empty);
    with_index(&mut shell);
    let body: gpui::SharedString = format!(
        "| Watch | Road | Weather |\n| --- | --- | --- |\n| First watch | North | Rain all night |\n\n{}### Ford\n\n{}",
        "On the road.\n\n".repeat(80),
        "More words.\n\n".repeat(80)
    )
    .into();
    let scroll = gpui::ScrollHandle::new();
    let column = scroll.clone();
    let frames = Rc::new(std::cell::Cell::new(0usize));
    let counted = frames.clone();
    let preview: Preview = Rc::new(move |_, _, _| {
        let frame = counted.get();
        counted.set(frame + 1);
        let width = [300., 360., 420.][frame.min(2)];
        div()
            .size_full()
            .bg(colors().page)
            .p(L)
            .child(crate::gui::kit::scroll::taking_asks(
                &column,
                div()
                    .id("reader-column")
                    .w(px(width))
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&column)
                    .child(
                        kit::markdown("settling", body.clone())
                            .document(NOTE_ID)
                            .lands(&pane_landing())
                            .jump_in(&column)
                            .into_any_element(),
                    ),
            ))
            .into_any_element()
    });
    kit::markdown::INCOMPLETE_PAINTS.with(|n| n.set(0));
    shell.update(|root, _, cx| {
        pane_ask("Ford", &scroll);
        root.pages.reader.preview = Some(preview);
        cx.notify();
    });
    shell.settle();
    let incomplete = kit::markdown::INCOMPLETE_PAINTS.with(|n| n.get());
    assert!(
        incomplete >= 2,
        "the request waited through incomplete frames: {incomplete}"
    );
    assert_eq!(pane_pending(), None);
    let heading = shell
        .texts()
        .into_iter()
        .find(|(words, _)| words == "Ford")
        .map(|(_, bounds)| bounds.top() - scroll.bounds().top());
    assert!(
        heading.is_some_and(|y| y.abs() < px(6.)),
        "the view reached Ford after {incomplete} incomplete frames: {heading:?}, offset {:?}",
        scroll.offset().y
    );
}

/// Rest the pointer at `at` (no button held), and settle.
pub(crate) fn rest_pointer(shell: &mut Shell, at: gpui::Point<gpui::Pixels>) {
    shell.update(move |_, window, cx| {
        window.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: at,
                pressed_button: None,
                modifiers: gpui::Modifiers::default(),
            }),
            cx,
        );
    });
    shell.settle();
}

/// The window's link card (`kit::link_card`).
pub(crate) fn card_state(shell: &mut Shell) -> kit::link_card::State {
    shell.read(|root| kit::link_card::state(&root.cards))
}

/// The cards made, and the note links read in the link index, so far on this thread.
fn card_builds() -> (usize, usize) {
    (
        kit::link_card::BUILDS.with(std::cell::Cell::get),
        kit::markdown::RESOLVES.with(std::cell::Cell::get),
    )
}

/// A link's card: it waits `WAIT` after the pointer rests on the link or the keyboard comes to
/// it, and reads nothing before; it is made once per show; it opens under the link (above it at
/// the window's bottom edge, inside the window at its right edge) and never over the link, nor
/// over any line of a wrapped link; it takes no press; and Escape (first of the window's Escapes:
/// over an open Lookup and an open find bar), the pointer leaving, a press of any button and the
/// keyboard moving on hide it.
#[test]
fn a_link_card_waits_shows_beside_its_link_and_hides() {
    use kit::link_card::{State, WAIT};
    let window = gpui::size(px(960.0), px(1080.0));
    let mut shell = Shell::with_size("link-card", Seed::World, window);
    with_index(&mut shell);
    const SOURCE: &str =
        "[[Verori|The home country]] lies past the river.\n\n[[Verori|The far road]] runs north.";
    let find = kit::FindHandle::default();
    let bar = find.clone();
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |column| {
        div()
            .relative()
            .child(bar.region())
            .child(kit::FindBar::new("card-find", &bar))
            .child(
                kit::markdown("card-note", SOURCE)
                    .jump_in(column)
                    .find(&bar),
            )
            .into_any_element()
    });
    // Lookup is open: Escape that hides a card leaves it open.
    shell.update(|root, _, cx| {
        root.app.lookup.open = true;
        cx.notify();
    });
    shell.settle();
    let link = shell.bounds("The home country").expect("the link");
    let away = gpui::point(px(900.0), px(1000.0));
    // The pointer rests on the link: nothing is read in the index or made before the wait ends.
    let (builds, resolves) = card_builds();
    rest_pointer(&mut shell, link.center());
    assert!(matches!(card_state(&mut shell), State::Waiting { .. }));
    shell.wait(WAIT - std::time::Duration::from_millis(100));
    assert_eq!(
        card_builds(),
        (builds, resolves),
        "no card is made and no link read before the wait ends"
    );
    assert!(
        shell.bounds("Link card").is_none(),
        "no card before the wait"
    );
    shell.wait(std::time::Duration::from_millis(150));
    let card = shell.bounds("Link card").expect("the card after the wait");
    assert_eq!(
        card_builds(),
        (builds + 1, resolves),
        "one card made for one show, and no link read again"
    );
    assert!(
        card.top() >= link.bottom() && !card.intersects(&link),
        "the card opens under its link, clear of it: {card:?} {link:?}"
    );
    // Quiet frames draw the card made once.
    for _ in 0..3 {
        shell.update(|_, _, cx| cx.notify());
    }
    shell.settle();
    assert_eq!(
        card_builds(),
        (builds + 1, resolves),
        "a quiet frame makes no card"
    );
    // Escape hides it, and Lookup stays open; it stays hidden while the pointer stays.
    shell.press("escape");
    assert!(shell.bounds("Link card").is_none(), "Escape hides the card");
    assert!(
        shell.read(|root| root.app.lookup.open),
        "the card took the Escape, not Lookup"
    );
    shell.wait(WAIT * 2);
    assert!(
        shell.bounds("Link card").is_none(),
        "a hidden card stays hidden"
    );
    // The pointer leaves: the card's link is let go; a rest that ends before the wait shows none.
    rest_pointer(&mut shell, away);
    assert_eq!(card_state(&mut shell), State::Idle, "the pointer left");
    rest_pointer(&mut shell, link.center());
    shell.wait(WAIT / 2);
    rest_pointer(&mut shell, away);
    shell.wait(WAIT * 2);
    assert!(
        shell.bounds("Link card").is_none(),
        "a short rest shows no card"
    );
    assert_eq!(card_builds().0, builds + 1, "a short rest makes no card");
    // A right press hides a card, even on its link (the pointer stays there).
    rest_pointer(&mut shell, link.center());
    shell.wait(WAIT + std::time::Duration::from_millis(50));
    assert!(shell.bounds("Link card").is_some());
    shell.button_at(
        link.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::default(),
    );
    assert!(
        shell.bounds("Link card").is_none(),
        "a right press hides the card"
    );
    rest_pointer(&mut shell, away);
    // With the find bar's field on the keyboard, Escape hides the card first; the next closes
    // the bar.
    shell.update(|_, window, cx| find.open(window, cx));
    shell.settle();
    assert!(shell.update(|_, window, _| kit::find::bar_has_keyboard(window)));
    // The bar takes its row: the link moves down.
    let found = shell
        .bounds("The home country")
        .expect("the link under the bar");
    rest_pointer(&mut shell, found.center());
    shell.wait(WAIT + std::time::Duration::from_millis(50));
    assert!(shell.bounds("Link card").is_some(), "the card over a find");
    shell.press("escape");
    assert!(
        shell.bounds("Link card").is_none() && find.is_open(),
        "Escape hides the card first: the find bar stays open"
    );
    shell.press("escape");
    assert!(!find.is_open(), "the next Escape is the find bar's");
    rest_pointer(&mut shell, away);
    // A shown card goes when the pointer leaves.
    rest_pointer(&mut shell, link.center());
    shell.wait(WAIT + std::time::Duration::from_millis(50));
    assert!(shell.bounds("Link card").is_some());
    rest_pointer(&mut shell, away);
    assert!(
        shell.bounds("Link card").is_none(),
        "the pointer left: no card"
    );
    // The keyboard: Tab to the link shows its card after the wait, with no pointer on it; Tab
    // on to the next link moves the card to it; Escape hides it.
    let ring = format!("{}The home country", kit::markdown::FOCUSED);
    for _ in 0..80 {
        if shell.bounds(&ring).is_some() {
            break;
        }
        shell.press("tab");
    }
    assert!(shell.bounds(&ring).is_some(), "Tab reaches the link");
    shell.wait(WAIT + std::time::Duration::from_millis(50));
    let card = shell.bounds("Link card").expect("the keyboard's card");
    assert!(
        !card.intersects(&link),
        "the keyboard's card is clear of its link"
    );
    shell.press("tab");
    let far = shell.bounds("The far road").expect("the second link");
    assert!(
        shell
            .bounds("Link card")
            .is_none_or(|card| card.top() >= far.bottom()),
        "the first link's card went with the keyboard"
    );
    shell.wait(WAIT + std::time::Duration::from_millis(50));
    let card = shell.bounds("Link card").expect("the second link's card");
    assert!(card.top() >= far.bottom(), "the card is the second link's");
    shell.press("escape");
    assert!(
        shell.bounds("Link card").is_none(),
        "Escape hides the keyboard's card"
    );
    // A press on the link follows it, and its card goes.
    rest_pointer(&mut shell, link.center());
    shell.wait(WAIT + std::time::Duration::from_millis(50));
    assert!(shell.bounds("Link card").is_some());
    shell.click_at(link.center());
    assert!(
        shell.read(|root| root.app.lookup.open),
        "the press followed the link"
    );
    assert!(
        shell.bounds("Link card").is_none(),
        "a press hides the card"
    );
    shell.press("escape");
    rest_pointer(&mut shell, away);
    // A link that wraps, in a narrow reader: the card opens clear of every line of it, and
    // the pointer moving from its first line to its second keeps one card.
    // Under it, a link the card covers: a press through the card reaches it.
    const WRAPPED: &str =
        "[[Verori|the old home country of the river folk]] lies far.\n\n[[Verori|Below]]";
    let followed = Rc::new(std::cell::Cell::new(0));
    let count = followed.clone();
    show_scrolled(&mut shell, 160.0, move |column| {
        let count = count.clone();
        kit::markdown("card-wrapped", WRAPPED)
            .jump_in(column)
            .on_note(move |_, _, _| count.set(count.get() + 1))
            .into_any_element()
    });
    let first = shell
        .bounds("the old home country of the river folk")
        .expect("the wrapped link's first line");
    let second = gpui::point(first.left() + px(4.0), first.bottom() + px(6.0));
    rest_pointer(&mut shell, first.center());
    shell.wait(WAIT / 2);
    rest_pointer(&mut shell, second);
    let state = card_state(&mut shell);
    assert!(
        matches!(state, State::Waiting { .. }),
        "the second line is the same link: its wait goes on: {state:?} {first:?} {second:?} {:?}",
        shell
            .texts()
            .into_iter()
            .filter(|(t, _)| t.contains("river") || t.contains("Below"))
            .collect::<Vec<_>>()
    );
    shell.wait(WAIT / 2 + std::time::Duration::from_millis(50));
    let card = shell.bounds("Link card").expect("the wrapped link's card");
    let lines =
        gpui::Bounds::from_corners(first.origin, gpui::point(first.right(), second.y + px(4.0)));
    assert!(
        !card.intersects(&first) && !card.contains(&second) && !card.intersects(&lines),
        "the card is clear of both lines: {card:?} {first:?} {second:?}"
    );
    // A press through the card's box lands on the link under it, not on the card.
    // The link's own box (the paragraph's, of the same words, is wider).
    let below = kit::probe::find_all("Below")
        .into_iter()
        .min_by(|a, b| f32::from(a.size.width).total_cmp(&f32::from(b.size.width)))
        .expect("the link under the card");
    assert!(
        card.intersects(&below),
        "the card covers the link under it: {card:?} {below:?}"
    );
    let under = card.intersect(&below).center();
    shell.click_at(under);
    assert_eq!(
        followed.get(),
        1,
        "the press went through the card to the link"
    );
    assert!(shell.bounds("Link card").is_none(), "and the card went");
    rest_pointer(&mut shell, away);
    // At the window's bottom right corner the card opens above its link, inside the window.
    let preview: super::Preview = Rc::new(|_, _, _| {
        div()
            .size_full()
            .bg(colors().page)
            .flex()
            .flex_col()
            .justify_end()
            .items_end()
            .p(L)
            .child(
                div()
                    .w(px(120.0))
                    .child(kit::markdown("card-corner", "[[Verori|Home]] is far.")),
            )
            .into_any_element()
    });
    shell.update(|root, _, cx| {
        root.pages.reader.preview = Some(preview);
        cx.notify();
    });
    shell.settle();
    let corner = shell.bounds("Home").expect("the corner link");
    rest_pointer(&mut shell, corner.center());
    shell.wait(WAIT + std::time::Duration::from_millis(50));
    let state = card_state(&mut shell);
    let card = shell
        .bounds("Link card")
        .unwrap_or_else(|| panic!("the corner link's card: {state:?} {corner:?}"));
    assert!(
        card.bottom() <= corner.top() && !card.intersects(&corner),
        "at the bottom edge the card opens above its link: {card:?} {corner:?}"
    );
    assert!(
        card.left() >= px(0.0) && card.right() <= window.width && card.top() >= px(0.0),
        "the card stays inside the window: {card:?}"
    );
    shell.capture("reader__link-card-corner__960x1080");
}

/// Each kind of object a link opens has a card with its facts, made by the call its press makes:
/// the card names the very object the press opens. A link to two notes or to none says so in the
/// Reader's words. Invented entries only.
#[test]
fn a_link_card_names_what_its_press_opens() {
    use crate::lookup::card::{Card, LINK_MANY, LINK_MISSING};
    use kit::link_card::{State, WAIT};
    let mut shell = Shell::with_size(
        "link-card-kinds",
        Seed::World,
        gpui::size(px(1920.0), px(1080.0)),
    );
    with_index(&mut shell);
    let campaign = shell.read(|root| root.app.campaigns.active_campaign().unwrap().path);
    let note = |path: &str, id: u128, fields: &str, body: &str| {
        let fields = format!("splat_id: {}\n{fields}", uuid::Uuid::from_u128(id));
        let text = splat::content::formats::fixture(path, &fields, body).unwrap();
        let path = campaign.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    note(
        "Creatures/Glass Heron.md",
        0x4e01,
        "splat_kind: creature\nsplat_name: Glass Heron\nsplat_creature: {size: medium, type: beast, cr_text: '2 (XP 450; PB +2)', movement_text: '20 ft., fly 60 ft.', hit_points_text: '27 (5d8 + 5)'}\nsplat_stats:\n  max_hp: {value: 27}\n  armor_class: {value: 14}\n  initiative: {value: 3}\n",
        "\n# Glass Heron\n\nIt wades in still pools.\n",
    );
    note(
        "Spells/Ember Thread.md",
        0x4e02,
        "splat_kind: spell\nsplat_name: Ember Thread\nsplat_spell: {level: 2, school: evocation, casting_time: Action, range_text: 60 feet, duration: up to 1 minute, concentration: true, ritual: false}\n",
        "\n# Ember Thread\n\nA line of light ties two foes.\n",
    );
    note(
        "Items/Lantern of Quiet.md",
        0x4e03,
        "splat_kind: item\nsplat_name: Lantern of Quiet\nsplat_item: {category: wondrous_item, rarity: rare}\n",
        "\n# Lantern of Quiet\n\nIts light makes no sound.\n",
    );
    for folder in ["North", "South"] {
        let path = campaign.join(format!("Places/{folder}/Twin Ford.md"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "A ford over the river.\n").unwrap();
    }
    shell.new_index_in_one_frame();
    shell.settle();
    const SOURCE: &str = concat!(
        "[[Glass Heron]] waits.\n\n",
        "**Ember Thread** burns.\n\n",
        "[[Lantern of Quiet]] glows.\n\n",
        "[[Verori]] rules.\n\n",
        "[[Twin Ford]] floods.",
    );
    // A row's link to a name no note has (a plan's scene link) is a link all the same: its card
    // says it opens nothing.
    let nowhere = shell.read(|root| {
        root.app
            .lookup
            .index()
            .map(|index| index.note_link("Nowhere Hall", None))
    });
    show_scrolled(&mut shell, f32::from(READER_MEASURE), move |column| {
        div()
            .child(kit::markdown("card-kinds", SOURCE).jump_in(column))
            .child(kit::Link::object(
                "card-missing",
                "Nowhere Hall",
                nowhere.clone(),
            ))
            .into_any_element()
    });
    let shown = |shell: &mut Shell, words: &str| -> Card {
        let link = shell
            .bounds(words)
            .unwrap_or_else(|| panic!("the link {words:?}"));
        rest_pointer(shell, link.center());
        shell.wait(WAIT + std::time::Duration::from_millis(50));
        let card = match card_state(shell) {
            State::Shown { card, .. } => (*card).clone(),
            other => panic!("{words:?}: no card: {other:?}"),
        };
        assert!(
            shell.bounds("Link card").is_some(),
            "{words:?}: the card is drawn"
        );
        rest_pointer(shell, gpui::point(px(1800.0), px(1000.0)));
        card
    };
    let drawn =
        |shell: &mut Shell, words: &str| shell.texts().iter().any(|(text, _)| text == words);
    // A link to two notes, pressed while Lookup shows no entry: Lookup opens with the choice.
    assert_eq!(shell.read(crate::gui::pages::lookup::reading), None);
    shell.click("Twin Ford");
    assert!(
        drawn(&mut shell, &format!("{LINK_MANY} Choose one.")),
        "Lookup offers the choice with no entry open"
    );
    for path in ["Places/North/Twin Ford.md", "Places/South/Twin Ford.md"] {
        assert!(drawn(&mut shell, path), "the choice {path:?}");
    }
    // #1172 (P2): the choice is a view of Lookup in its own right. A session link to the two
    // notes, pressed while Lookup reads a found note (a Timeline event), shows the choice, and
    // the keyboard picks each note.
    shell.update(|root, _, cx| {
        let id = root.app.timeline.add(crate::timeline::Kind::Event, None);
        if let Some(event) = root.app.timeline.event_mut(&id) {
            event.title = "Kestrel crossing".into();
        }
        cx.notify();
    });
    // Lookup reads its found notes again when it opens.
    shell.press("escape");
    shell.click("Lookup");
    shell.settle();
    for path in ["Places/North/Twin Ford.md", "Places/South/Twin Ford.md"] {
        shell.update(|root, _, cx| {
            root.app.lookup.set_query("kestrel crossing");
            cx.notify();
        });
        shell.settle();
        let showing = shell.read(|root| root.app.lookup.showing());
        assert!(
            matches!(showing, crate::lookup::panel_view::Showing::Written(_)),
            "Lookup reads the event: {showing:?}"
        );
        shell.update(|root, _, cx| {
            assert!(root.app.lookup.open_name("Twin Ford"));
            cx.notify();
        });
        shell.settle();
        assert_eq!(
            shell.read(|root| root.app.lookup.showing()),
            crate::lookup::panel_view::Showing::Choice
        );
        assert!(
            drawn(&mut shell, &format!("{LINK_MANY} Choose one.")),
            "the choice is drawn over the event"
        );
        let choice = shell
            .bounds(path)
            .unwrap_or_else(|| panic!("the choice {path:?}"));
        let mut reached = false;
        for _ in 0..80 {
            shell.press("tab");
            if crate::gui::kit::probe::focused()
                .is_some_and(|(bounds, _)| bounds.intersects(&choice))
            {
                reached = true;
                break;
            }
        }
        assert!(reached, "Tab reaches the choice {path:?}");
        shell.press("enter");
        assert_eq!(
            shell.read(crate::gui::pages::lookup::reading),
            Some(crate::world::note_id(path)),
            "Enter on {path:?} opens it"
        );
    }
    shell.press("escape");
    rest_pointer(&mut shell, gpui::point(px(1800.0), px(1000.0)));
    for (words, kind, facts, line) in [
        (
            "Glass Heron",
            "Creature",
            &["CR: 2", "AC: 14", "HP: 27", "Speed: 20 ft., fly 60 ft."][..],
            "It wades in still pools.",
        ),
        (
            "Ember Thread",
            "Spell",
            &[
                "Level: 2",
                "School: Evocation",
                "Casting time: Action",
                "Range: 60 feet",
                "Duration: up to 1 minute",
                "Concentration: Yes",
            ][..],
            "A line of light ties two foes.",
        ),
        (
            "Lantern of Quiet",
            "Magic item",
            &["Kind: Wondrous Item", "Rarity: Rare"][..],
            "Its light makes no sound.",
        ),
        ("Verori", "", &[][..], ""),
    ] {
        let card = shown(&mut shell, words);
        let Card::Object(object) = &card else {
            panic!("{words:?}: {card:?}");
        };
        assert_eq!(object.name, words);
        if !kind.is_empty() {
            assert_eq!(object.kind, kind, "{words:?}");
        }
        let said: Vec<String> = object
            .facts
            .iter()
            .map(|(label, value)| kit::fact::words(label, [value.as_str()]))
            .collect();
        assert_eq!(said, facts, "{words:?}: its facts");
        if !line.is_empty() {
            assert_eq!(object.line, line, "{words:?}: its first line");
        }
        // Drawn while it shows.
        let link = shell.bounds(words).unwrap();
        rest_pointer(&mut shell, link.center());
        shell.wait(WAIT + std::time::Duration::from_millis(50));
        for fact in facts
            .iter()
            .chain([&line].into_iter().filter(|line| !line.is_empty()))
        {
            assert!(drawn(&mut shell, fact), "{words:?}: {fact:?} is drawn");
        }
        // The press opens the object the card named.
        shell.click(words);
        let opened = shell.read(|root| {
            let id = crate::gui::pages::lookup::reading(root)?;
            let index = root.app.lookup.index()?;
            index.card(&index.destination_of(id)?)
        });
        assert_eq!(
            opened,
            Some(card),
            "{words:?}: the press opens the card's object"
        );
        shell.press("escape");
        rest_pointer(&mut shell, gpui::point(px(1800.0), px(1000.0)));
    }
    let verori = shown(&mut shell, "Verori");
    let Card::Object(verori) = verori else {
        panic!("Verori has a card");
    };
    assert!(
        !verori.line.is_empty(),
        "a World note's card has its first line"
    );
    assert_eq!(shown(&mut shell, "Twin Ford"), Card::Many, "{LINK_MANY}");
    assert_eq!(
        shown(&mut shell, "Nowhere Hall"),
        Card::Missing,
        "{LINK_MISSING}"
    );
    let link = shell.bounds("Twin Ford").unwrap();
    rest_pointer(&mut shell, link.center());
    shell.wait(WAIT + std::time::Duration::from_millis(50));
    assert!(
        drawn(&mut shell, LINK_MANY),
        "the Reader's words for two notes"
    );
    shell.capture("reader__link-card-many__1920x1080");
    let link = shell.bounds("Glass Heron").unwrap();
    rest_pointer(&mut shell, link.center());
    shell.wait(WAIT + std::time::Duration::from_millis(50));
    shell.capture("reader__link-card-creature__1920x1080");
}
