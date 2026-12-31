use super::*;
use crate::lookup::{ContentIndex, NoteFile};
use crate::markdown_view::LinkTarget::{Lookup, Missing, Note, Relative, Url};
use crate::world::Go;

fn of(source: Source) -> Inputs<'static> {
    Inputs {
        source,
        ..Inputs::default()
    }
}

fn read(note: &str, inputs: Inputs<'_>) -> PreparedBlocks {
    prepare(note, &inputs)
}

fn reader(note: &str) -> Vec<Block> {
    read(note, Inputs::default()).blocks
}

/// The blocks in words: `<label>` is a link, `[mark]` a list's mark.
fn shown(blocks: &[Block]) -> Vec<String> {
    let linked = |Cell { words, links, .. }: &Cell| {
        let mut text = words.text.clone();
        for link in links.iter().rev() {
            text.insert(link.range.end, '>');
            text.insert(link.range.start, '<');
        }
        text
    };
    let show = |block: &Block| match block {
        Block::Gap(_) => "gap".to_owned(),
        Block::Blank(_) => "blank".to_owned(),
        Block::Hidden { .. } => "hidden".to_owned(),
        Block::Managed(name) => format!("managed {name}"),
        Block::Rule { .. } => "rule".to_owned(),
        Block::Heading(words) => format!("heading {words}"),
        Block::Anchor(id) => format!("anchor {id}"),
        Block::Section { title, .. } => format!("section {title}"),
        Block::Figures(figures, caption) => format!("{} figures: {caption}", figures.len()),
        Block::Paragraph(p) => {
            let lead = p
                .lead
                .as_ref()
                .map(|lead| format!("[{}]", lead.text.trim_end()));
            let (words, links) = (p.words.clone(), p.links.clone());
            lead.unwrap_or_default()
                + &linked(&Cell {
                    words,
                    links,
                    caret: None,
                })
        }
        Block::QuoteStart(Quote::Plain) => "quote".to_owned(),
        Block::QuoteStart(kind) => format!("quote {kind:?}"),
        Block::QuoteEnd => "end".to_owned(),
        Block::Table(table) => {
            let row = |row: &Vec<Cell>| row.iter().map(linked).collect::<Vec<_>>().join("|");
            table.rows.iter().map(row).collect::<Vec<_>>().join("/")
        }
        Block::Fields(rows) => format!("fields {rows:?}"),
        Block::Embed(embed) => match &embed.shown {
            Embedded::Note { caption, words, .. } => format!("embed {caption}: {words}"),
            Embedded::Fault(words) => format!("fault {words}"),
        },
    };
    blocks.iter().map(show).collect()
}

fn paragraphs(blocks: &[Block]) -> impl Iterator<Item = &Paragraph> {
    blocks.iter().filter_map(|block| match block {
        Block::Paragraph(paragraph) => Some(&**paragraph),
        _ => None,
    })
}

fn links(blocks: &[Block]) -> Vec<LinkTarget> {
    let cells = blocks.iter().flat_map(|block| match block {
        Block::Table(table) => table
            .rows
            .concat()
            .into_iter()
            .flat_map(|c| c.links)
            .collect(),
        Block::Paragraph(p) => p.links.clone(),
        _ => Vec::new(),
    });
    cells.map(|link| link.target).collect()
}

/// The space around each line of a note in the editor: `before/after` of words, `[height]` of
/// empty lines.
#[test]
fn a_heading_stands_with_its_own_words() {
    for (note, writing, expected) in [
        ("Ash\n\n## Road\n\nElm", None, "0/0 [32] 0/0 [8] 0/0"),
        ("Ash\n\n### Road\n\nElm", None, "0/0 [28] 0/0 [8] 0/0"),
        // The file has no empty line there: the heading makes the space.
        ("Ash\n## Road\nElm", None, "0/0 32/8 0/0"),
        ("# Ash\n\n## Road", None, "0/0 [16] 0/0"),
        ("# Ash\n## Road", None, "0/8 8/0"),
        // More empty lines keep a row each.
        ("## Road\n\n\nElm", None, "0/8 [48] 0/0"),
        // The next words go on the last line of the note, or on an empty line in it.
        ("## Road\n\n", None, "0/8 [48]"),
        ("## Road\n\nElm", Some(8), "0/8 [24] 0/0"),
    ] {
        let inputs = Inputs {
            writing,
            ..of(Source::Visual)
        };
        let spaces = read(note, inputs).blocks;
        let spaces = spaces.iter().filter_map(|block| match block {
            Block::Paragraph(p) => Some(format!("{}/{}", p.before.as_f32(), p.after.as_f32())),
            Block::Blank(height) => Some(format!("[{}]", height.as_f32())),
            _ => None,
        });
        assert_eq!(spaces.collect::<Vec<_>>().join(" "), expected, "{note:?}");
    }

    // A section reader starts below the note title. Only the first subheading
    // loses the gap that separates it from earlier text.
    let note = "# Ash\n\n## Road\n\nElm\n\n## Pier";
    let gaps = |start| {
        let inputs = Inputs {
            mode: Mode::Tile,
            start,
            ..of(Source::Note)
        };
        read(note, inputs)
            .blocks
            .into_iter()
            .filter_map(|block| match block {
                Block::Gap(space) => Some(space),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let gap = page::above(HeadingLevel::H2) - S;
    assert_eq!(gaps(0), [Pixels::ZERO, gap, gap]);
    assert_eq!(gaps("# Ash\n".len()), [Pixels::ZERO, Pixels::ZERO, gap]);

    // In an editor the heading's paragraph owns the gap. The second heading
    // keeps its own gap, and the two empty lines remain part of the source.
    let start = "# Ash\n".len();
    let note = "# Ash\n## Road\n### Pier\n\n\nElm";
    let inputs = Inputs {
        mode: Mode::Tile,
        start,
        ..of(Source::Visual)
    };
    let prepared = read(note, inputs);
    let before = paragraphs(&prepared.blocks)
        .filter(|p| p.heading.is_some())
        .map(|p| p.before)
        .collect::<Vec<_>>();
    assert_eq!(before, [Pixels::ZERO, Pixels::ZERO, L - page::BELOW]);
    let blanks = prepared.blocks.iter().filter_map(|block| match block {
        Block::Blank(height) => Some(*height),
        _ => None,
    });
    assert_eq!(blanks.collect::<Vec<_>>(), [Type::Prose.line_px() * 2.]);
}

/// The look of the stretch that is exactly `words`.
fn look(blocks: &[Block], words: &str) -> Look {
    let looks = paragraphs(blocks).flat_map(|p| {
        p.words
            .looks
            .iter()
            .map(|(range, look)| (&p.words.text[range.clone()], *look))
    });
    let mut found = looks.filter(|(text, _)| *text == words);
    found
        .next()
        .unwrap_or_else(|| panic!("no stretch {words:?}"))
        .1
}

#[test]
fn blocks_keep_headings_lists_quotes_tables_and_links() {
    let (note, visual) = (Source::Note, Source::Visual);
    let tracked = Source::Tracked;
    for (mode, source, words, expected) in [
        // A note keeps Enter within a quote. A book can wrap its source at any word.
        (
            Mode::Reader,
            note,
            "> Fog.\n> Rain.",
            &["quote", "Fog.\nRain.", "end", "gap"][..],
        ),
        (
            Mode::Reader,
            tracked,
            "> Fog.\n> Rain.",
            &["quote", "Fog. Rain.", "end", "gap"],
        ),
        (
            Mode::Reader,
            tracked,
            "# Title\n\nSome **strong** words with [a link](https://a.example).\n\n## Part\n\n\
             - one\n- two\n  1. inner\n\n> quoted\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n\
             ```\ncode\n```\n\n---\n",
            &[
                "gap",
                "heading Title",
                "Title",
                "Some strong words with <a link>.",
                "gap",
                "heading Part",
                "Part",
                "rule",
                "gap",
                "[•]one",
                "[•]two",
                "[1.]inner",
                "quote",
                "quoted",
                "end",
                "gap",
                "A|B/1|2",
                "code",
                "rule",
            ],
        ),
        // Only the mark that starts an item is a task.
        (
            Mode::Reader,
            tracked,
            "- [x] Done\n- Keep [ ] and [x] here.\n\n[ ] Not a task.\n",
            &[
                &format!("[{}]Done", icons::phosphor::CHECK_SQUARE),
                "[•]Keep [ ] and [x] here.",
                "[ ] Not a task.",
            ],
        ),
        (
            Mode::Reader,
            tracked,
            "3. [ ] [Read](splat-note:Rook)",
            &[&format!("[3. {}]<Read>", icons::phosphor::SQUARE)],
        ),
        // A callout draws its title in place of its marker. A closed one shows only its title.
        (
            Mode::Reader,
            tracked,
            "> [!warning] Bridge %% secret %% out\n> The ford is deep.\n\n\
             > [!tip]-\n> Hidden words.\n\n> > [!NOTE]\n> > Inner.\n",
            &[
                "quote Warning",
                "Warning · Bridge  out\nThe ford is deep.",
                "end",
                "gap",
                "quote Callout",
                "Tip",
                "end",
                "gap",
                "quote",
                "quote Callout",
                "Note\nInner.",
                "end",
                "gap",
                "end",
                "gap",
            ],
        ),
        // A block id is a landing. An id in a link, in emphasis or in code is words.
        (
            Mode::Reader,
            tracked,
            "The ford. ^ford-1\n\n- Rope ^rope\n\nNo id^here.\n\nSee [it ^a](https://a.example)\n\n\
             Is *deep ^b*\n\nCode `x ^c`\n\nSee [it](https://a.example) ^after\n",
            &[
                "anchor ford-1",
                "The ford.",
                "anchor rope",
                "[•]Rope",
                "No id^here.",
                "See <it ^a>",
                "Is deep ^b",
                "Code x ^c",
                "anchor after",
                "See <it>",
            ],
        ),
        // The Reader hides comments. The editor shows a mark where each one starts.
        (
            Mode::Reader,
            tracked,
            "Seen %% hidden %% seen.\n\n%%\nA hidden block.\n\n# Hidden\n%%\n\nAfter.\n",
            &["Seen  seen.", "After."],
        ),
        (
            Mode::Reader,
            visual,
            "Seen %% [[hidden]] https://a.example/x %% seen.\n\n%%\n| A | B |\n|---|---|\n| 1 | 2 |\n%%\n\nAfter.",
            &["Seen ⋯ seen.", "blank", "hidden", "blank", "After."],
        ),
        (
            Mode::Reader,
            visual,
            "\n\n# T\n\nWords.\n",
            &["blank", "heading T", "T", "blank", "Words.", "blank"],
        ),
        // A dense field table is field rows.
        (
            Mode::Dense,
            tracked,
            "| Field | Value |\n|---|---|\n| hit_points | 22 |\n",
            &[r#"fields [["hit_points", "22"]]"#],
        ),
        // An inventory shows its items by name, without its keys.
        (
            Mode::Reader,
            tracked,
            "<!-- splat:inventory -->\n\n| Key | Item | Quantity | Equipment | Attuned | Link |\n\
             | --- | --- | --- | --- | --- | --- |\n| item_1 | `33` | 2 | carried | false | Dagger |\n",
            &["Item|Quantity|Equipment|Attuned/Dagger|2|carried|—"],
        ),
        // Every cell past the head's is drawn, without its comments.
        (
            Mode::Reader,
            tracked,
            "| A | B |\n|---|---|\n| 1 | 2 | 3 | | x \\| y\n| 7 |\n| 8 | 9 | %% dusk %% |\n",
            &["A|B/1|2|3||x | y/7|/8|9|"],
        ),
        // A hidden cell stays empty, so the cells after it keep their columns. A hidden row goes.
        (
            Mode::Reader,
            tracked,
            "|Room|DC|Treasure|\n|---|---|---|\n|Hall|%%15%%|Gold|\n| Well %%| 12 |%% Silver |\n\
             %%|Vault|20|Gems|%%\n|Attic|5|Moths|\n",
            &["Room|DC|Treasure/Hall||Gold/Well || Silver/Attic|5|Moths"],
        ),
    ] {
        let read = read(
            words,
            Inputs {
                mode,
                source,
                ..Inputs::default()
            },
        );
        assert_eq!(shown(&read.blocks), expected, "{words}");
    }
    // The words of a callout stand upright. A quote in it has its own look.
    let blocks = reader("> Fog.\n\n> [!Read-aloud] Dusk\n> Bells.\n>\n> > Rain.");
    let roles = ["Fog.", "Bells.", "Rain."].map(|words| look(&blocks, words).role);
    assert_eq!(roles, [Type::ProseItalic, Type::Prose, Type::ProseItalic]);
    let blocks = reader("- one\n- two\n  1. inner\n\nSee [it](https://a.example).");
    let spaces: Vec<_> = paragraphs(&blocks).map(|p| (p.depth, p.after)).collect();
    assert_eq!(spaces, [(1, S), (1, XS), (2, M), (0, S)]);
    // In a note to read, only an empty line stands between two items, as in the editor.
    let quote = read("> - one\n> - two\n>\n> - three", of(note)).blocks;
    let note = read("- one\n- two\n  1. inner\n\n- three", of(note)).blocks;
    let spaces: Vec<_> = paragraphs(&note).map(|p| p.after).collect();
    let next = -crate::gui::theme::LINE_GAP;
    assert_eq!(spaces, [next, next, S, M]);
    let spaces: Vec<_> = paragraphs(&quote).map(|p| p.after).collect();
    assert_eq!(spaces[..2], [next, S], "the empty line of a quote is `>`");
    let linked = paragraphs(&blocks).last().unwrap();
    assert_eq!(linked.words.line, XL, "a linked line is a full target tall");
    assert_eq!(display_field_value(r#"["a","b"]"#), "a, b");
    assert_eq!(display_field_value("true"), "Yes");
}

#[test]
fn callouts_fold_by_their_own_place() {
    let note =
        "> [!note]- Outer\n> Words.\n> > [!tip]+ Inner\n> > More.\n\n> [!faq]- Last\n> End.\n";
    let folds = |at: usize, all_open: bool, source| {
        // The DM's press turns the callout from how the note, or Find, shows it.
        let pressed = |key: FoldKey| (key.at == at).then_some(!all_open);
        let inputs = Inputs {
            pressed: Some(&pressed),
            all_open,
            source,
            ..Inputs::default()
        };
        let blocks = read(note, inputs).blocks;
        let marks = paragraphs(&blocks).filter_map(|p| p.fold.clone());
        let marks = marks.map(|fold| match fold.key {
            FoldOf::Callout(key) => (key.at, fold.open, fold.control),
            FoldOf::Heading(_) => unreachable!(),
        });
        marks.collect::<Vec<_>>()
    };
    let [outer, inner, last] = ["[!note]", "[!tip]", "[!faq]"].map(|at| note.find(at).unwrap());
    let read = Source::Tracked;
    assert_eq!(folds(9, false, read), [(0, false, outer), (2, false, last)]);
    assert_eq!(
        folds(0, false, read),
        [(0, true, outer), (1, true, inner), (2, false, last)]
    );
    assert_eq!(
        folds(9, true, read),
        [(0, true, outer), (1, true, inner), (2, true, last)]
    );
    assert_eq!(folds(0, true, read), [(0, false, outer), (2, true, last)]);
    assert_eq!(folds(9, false, Source::Visual), folds(9, false, read));
    // A closed callout covers the lines of its words: no blank row stands for them.
    let visual = super::prepare(note, &of(Source::Visual));
    assert_eq!(
        shown(&visual.blocks),
        [
            "quote Callout",
            "Note · Outer",
            "end",
            "blank",
            "quote Callout",
            "Faq · Last",
            "end",
            "blank"
        ]
    );
}

#[test]
fn the_drawn_words_keep_their_source_bytes() {
    let note = concat!(
        "# Héading\n\n",
        r"Plain **bold** *slant* ~~struck~~ `code` [link](https://example.test) ",
        r"[[Birch]] [[Alder|alias]] [[Ash|edge[é]]] \*escaped &amp; entity",
        "\nsoft break and `inline\ncode span`.\n\n",
        "- [x] listed\n  - nested\n\n",
        "> quoted `first\n> second`\n\n",
        "> [!warning] Bridge out\n> Deep.\n\n",
        "```\ncafé [[literal]]\nsecond line\n```\n\n",
        "*caption* ([image](map.png)) beside the figure.\n\n",
        "Before %% note %% after.\n\n",
        "| Bell | Post |\n| --- | --- |\n| North *gate* | [Ring](bell.md) \\| wait |\n",
    );
    let index = ContentIndex::load(&[], None).unwrap();
    let art = |url: &str| (url == "map.png").then(|| PathBuf::from("map.png"));
    for source in [
        Source::Tracked,
        Source::Note,
        Source::Visual,
        Source::Literal,
    ] {
        let inputs = Inputs {
            index: Some(&index),
            art: Some(&art),
            source,
            ..Inputs::default()
        };
        let read = read(note, inputs);
        let cells: Vec<_> = read
            .blocks
            .iter()
            .flat_map(|block| match block {
                Block::Paragraph(p) => vec![p.words.clone()],
                Block::Table(table) => table
                    .rows
                    .concat()
                    .into_iter()
                    .map(|cell| cell.words)
                    .collect(),
                _ => Vec::new(),
            })
            .collect();
        for word in [
            "Héading",
            "Plain",
            "bold",
            "slant",
            "struck",
            "code",
            "link",
            "Birch",
            "alias",
            "edge",
            "escaped",
            "entity",
            "soft break",
            "inline",
            "code span",
            "listed",
            "nested",
            "quoted",
            "first",
            "second",
            "Bridge out",
            "Deep",
            "café",
            "[[literal]]",
            "second line",
            "caption",
            "beside the figure",
            "Before",
            "after",
            "Bell",
            "North",
            "gate",
            "Ring",
            "wait",
        ] {
            let at = |words: &Words| Some((words.source.clone(), words.text.find(word)?));
            let (map, at) = cells
                .iter()
                .find_map(at)
                .unwrap_or_else(|| panic!("no {word:?}"));
            let start = note.find(word).unwrap();
            for (byte, _) in word.char_indices() {
                let from = map.at(at + byte, false);
                assert_eq!(from, Some(start + byte), "{word:?} in {source:?}");
            }
            let end = map.at(at + word.len(), true);
            assert_eq!(
                end,
                Some(start + word.len()),
                "the end of {word:?} in {source:?}"
            );
        }
        // The rows are in the order of the source. In the editor they cover each line once.
        let rows = &read.rows;
        assert!(
            rows.windows(2)
                .all(|pair| pair[0].source.start <= pair[1].source.start)
        );
        if source.written() {
            let mut end = 0;
            for row in rows.iter().filter(|row| !row.source.is_empty()) {
                assert_eq!(row.source.start, end, "{source:?}");
                end = row.source.end;
            }
            assert_eq!(end, note.len(), "{source:?}");
        }
    }
    // Code over a line break keeps its bytes.
    let text = "On `long\nriverwalk`.";
    let read = read(text, of(Source::Visual));
    let words = &paragraphs(&read.blocks).next().unwrap().words;
    let at = words.text.find("riverwalk").unwrap() + 3;
    assert_eq!(
        words.source.at(at, false),
        text.find("riverwalk").map(|at| at + 3)
    );
}

#[test]
fn bold_names_link_to_lookup_and_written_links_keep_their_targets() {
    let index = ContentIndex::load(&[], None).unwrap();
    let with = |note: &str, index| {
        read(
            note,
            Inputs {
                index,
                ..Inputs::default()
            },
        )
        .blocks
    };
    let indexed = |note: &str| with(note, Some(&index));
    let Go::Item(at, _) = index.resolve_link("Aboleth", None) else {
        panic!("the built-in creature resolves");
    };
    let id = index.items[at].entry.id;
    let fireball = || Lookup("Fireball".into());
    let ball = || Note("Fireball".into());
    let web = |url: &str| Url(url.into());
    for note in [
        "Cast [[Fireball|]] ^cast",
        "Cast [ ](https://a.example) ^cast",
    ] {
        for blocks in [indexed(note), read(note, of(Source::Note)).blocks] {
            let [Block::Anchor(id), Block::Paragraph(line)] = &blocks[..] else {
                panic!("{note}: {blocks:?}");
            };
            assert_eq!(id, "cast");
            assert_eq!(line.words.text, "Cast", "{note}");
            assert!(line.links.is_empty(), "{note}: {:?}", line.links);
        }
    }
    for (note, expected, targets) in [
        ("Cast **Fireball**.", "Cast <Fireball>.", vec![fireball()]),
        ("Cast ***Fireball***.", "Cast <Fireball>.", vec![fireball()]),
        ("**Oren** speaks.", "Oren speaks.", vec![]),
        (
            "**Docket __the clerk__ arrives**.",
            "Docket the clerk arrives.",
            vec![],
        ),
        ("`**Fireball**`", "**Fireball**", vec![]),
        ("**`Fireball`**", "Fireball", vec![]),
        ("Cast [[Fireball]].", "Cast <Fireball>.", vec![ball()]),
        (
            "See [[Guide.pdf|the guide]] and [[Bestiary.html]].",
            "See the guide and Bestiary.html.",
            vec![],
        ),
        (
            "[[Bestiary.html.md|the notes]]",
            "<the notes>",
            vec![Missing("Bestiary.html.md".into())],
        ),
        ("See [[#Later]].", "See [[#Later]].", vec![]),
        (
            "Cast [[Fireball|the\nblast]].",
            "Cast [[Fireball|the blast]].",
            vec![],
        ),
        (
            "**[it](splat-note:Docket)**",
            "<it>",
            vec![Missing("Docket".into())],
        ),
        (
            "[**it**](splat-note:Docket)",
            "<it>",
            vec![Missing("Docket".into())],
        ),
        (
            "**Fireball** reads [**the rules**](https://a.example).",
            "<Fireball> reads <the rules>.",
            vec![fireball(), web("https://a.example")],
        ),
        // A relative link to a note is a note link. A picture and a web page are not notes.
        (
            "[it](Fireball.md), [this](../spells/Fire%20Wall.md#Damage), [map](map.png).",
            "<it>, <this>, map.",
            vec![ball(), Missing("../spells/Fire Wall#Damage".into())],
        ),
        // A group can store a creature by its id alone.
        (
            &format!("| Creature |\n| --- |\n| [[{id}]] |\n| [[{id}\\|The Keeper]] |"),
            "Creature/<Aboleth>/<The Keeper>",
            vec![Note(id.to_string()), Note(id.to_string())],
        ),
        // An open `|` in a link ends its cell, as Obsidian reads it.
        (
            "| Place | Cost |\n|---|---|\n| [[Fireball|Bridge]] | 2 gp |\n",
            "Place|Cost/[[Fireball|Bridge]]|2 gp",
            vec![],
        ),
        (
            "| Place | Cost |\n|---|---|\n| [[Fireball\\|Bridge]] | 2 gp |\n",
            "Place|Cost/<Bridge>|2 gp",
            vec![ball()],
        ),
        (
            "| Place | Cost |\n|---|---|\n| [[Guide.pdf\\|the guide]] | 2 gp |\n",
            "Place|Cost/the guide|2 gp",
            vec![],
        ),
        (
            "[[Old tide.canvas|the tide]]",
            "<the tide>",
            vec![Missing("Old tide.canvas".into())],
        ),
    ] {
        let blocks = indexed(note);
        assert_eq!(shown(&blocks), [expected], "{note}");
        assert_eq!(links(&blocks), targets, "{note}");
        // The index changes the words, never the blocks.
        let kinds = |blocks: &[Block]| {
            blocks
                .iter()
                .map(std::mem::discriminant)
                .collect::<Vec<_>>()
        };
        assert_eq!(kinds(&blocks), kinds(&with(note, None)), "{note}");
    }
    // A label stays plain even when it names a spell or a printed rule.
    let labelled =
        "Cast **[[Guide.pdf|Fireball]]** or **Fireball**. See [[Map.pdf|Prone]] or Prone.";
    let converted =
        crate::world::with_named_links(labelled, &Default::default(), &Default::default(), true);
    let markdown = "Cast [**Fireball**](Guide.pdf) or **Fireball**. See [Prone](Map.pdf) or Prone.";
    for text in [markdown, labelled, &converted] {
        let blocks = read(
            text,
            Inputs {
                index: Some(&index),
                rules: Some(Rules::Printed),
                ..Inputs::default()
            },
        )
        .blocks;
        assert_eq!(
            shown(&blocks),
            ["Cast Fireball or <Fireball>. See Prone or <Prone>."],
            "{text}"
        );
        assert!(matches!(&links(&blocks)[..], [Lookup(name), Note(_)] if name == "Fireball"));
    }

    // Pinned and embedded notes use the Markdown links written by the index.
    let rendered = [
        "[[Guide.pdf|the guide]]",
        "| Place | Cost |\n|---|---|\n| [[Guide.pdf\\|the guide]] | 2 gp |\n",
        "[[Old tide.canvas|the tide]]",
    ]
    .map(|text| {
        let note =
            crate::world::with_named_links(text, &Default::default(), &Default::default(), true);
        let blocks = indexed(&note);
        (shown(&blocks), links(&blocks))
    });
    assert_eq!(
        rendered,
        [
            (vec!["the guide".to_owned()], vec![]),
            (vec!["Place|Cost/the guide|2 gp".to_owned()], vec![]),
            (
                vec!["<the tide>".to_owned()],
                vec![Missing("Old tide.canvas".into())]
            ),
        ],
        "the index must leave handouts plain and keep canvas repairs"
    );
    assert_eq!(
        links(&indexed("## **Fireball**\n\n```\n**Fireball**\n```")),
        []
    );
    // A written link works while the campaign loads.
    for source in [Source::Note, Source::Visual] {
        let handout = read("See [[Guide.pdf|the guide]].", of(source)).blocks;
        assert_eq!(shown(&handout), ["See the guide."]);
        assert!(links(&handout).is_empty());
        let note = "Visit [[Verori|the rookery]] by [the ford](./Ferry%20Landing.md).";
        let waiting = read(note, of(source)).blocks;
        assert_eq!(shown(&waiting), ["Visit <the rookery> by <the ford>."]);
        let ford = Relative("./Ferry%20Landing.md".into());
        assert_eq!(links(&waiting), [Note("Verori".into()), ford]);
    }
    // A roll and a missing link keep their targets, and a missing link has its own look.
    use crate::content::dice_text::{D20, RollLink};
    let roll = RollLink::d20(D20::Check, 6, "Strength");
    let blocks = reader(&format!(
        "Roll {} or [Gone](splat-missing:Gone).",
        roll.markdown("+6")
    ));
    assert_eq!(shown(&blocks), ["Roll <+6> or <Gone>."]);
    let gone = look(&blocks, "Gone");
    assert_eq!(
        (gone.dots, gone.underline),
        (Some(colors().result.warning), None)
    );
    let number = look(&blocks, "+6");
    assert_eq!((number.color, number.underline), (colors().text, None));
    assert_eq!((number.dots, number.fill), (Some(colors().rule), None));
    assert_eq!(
        links(&blocks),
        [LinkTarget::Roll(roll), Missing("Gone".into())]
    );
    // The notes of an event have no headings, and a session note has.
    for (path, leads) in [("Sessions/Timeline.md", false), ("Sessions/12.md", true)] {
        let from = NoteFile::new(uuid::Uuid::from_u128(12), path);
        let inputs = Inputs {
            index: Some(&index),
            from: Some(&from),
            ..Inputs::default()
        };
        let blocks = read("See [[#Later]].", inputs).blocks;
        assert_eq!(!links(&blocks).is_empty(), leads, "{path}: {blocks:?}");
    }
    // A table rolls from its own columns. Its linked first cell keeps its link.
    let blocks = indexed(
        "| [d4](https://a.example) | Result |\n|---|---|\n| 1-2 | A [[Pack|pack]] |\n| 3-4 | Rain |\n",
    );
    let Some(Block::Table(table)) = blocks.first() else {
        panic!("a table: {blocks:?}")
    };
    let rolls = table.roll().unwrap().unwrap();
    assert_eq!(
        (rolls.rows[0].1.text.as_str(), table.text(1, 2)),
        ("A [[Pack", "pack]]")
    );
    assert!(table.implied && table.control.is_some() && !table.rows[0][0].links.is_empty());
}

#[test]
fn dice_roll_in_rules_and_not_in_notes() {
    let words = "# Cast 1d4\n\nIt takes 8d6 Fire damage, or `2d6`, on a d20. Regain **2d4 + 2**.\n\n\
                 | 1d8 | Hit |\n|---|---|\n| 1 | Lose 1d6 |\n";
    let rules = Inputs {
        rules: Some(Rules::Own),
        entry: "Fireball",
        ..Inputs::default()
    };
    let blocks = read(words, rules).blocks;
    let text = shown(&blocks).join("\n");
    assert!(
        text.contains("It takes <8d6> Fire damage, or 2d6, on a d20. Regain <2d4 + 2>."),
        "{text}"
    );
    assert!(
        text.contains("Lose <1d6>") && text.contains("Cast 1d4"),
        "{text}"
    );
    let c = colors();
    let dice = look(&blocks, "8d6");
    let plain = look(&blocks, " Fire damage, or ");
    assert_eq!((dice.color, dice.underline), (plain.color, None));
    assert_eq!(
        (dice.dots, dice.fill, plain.dots),
        (Some(c.rule), None, None)
    );
    assert_ne!(dice.color, c.accent, "blue is for a link");
    let note = reader(words);
    assert!(links(&note).is_empty(), "a note keeps its words");

    for label in ["[2d6](Rolls.pdf)", "[[Rolls.pdf|2d6]]"] {
        let named = read(&format!("See {label}, then roll 2d6."), rules);
        assert_eq!(
            shown(&named.blocks),
            ["See 2d6, then roll <2d6>."],
            "{label}"
        );
    }
}

#[test]
fn words_keep_their_marks_and_figures_their_captions() {
    let c = colors();
    let blocks = reader("Roll `1d20` ~~old~~ now, *One _two_ three* and [it](https://a.example).");
    let code = look(&blocks, "1d20");
    assert_eq!((code.role, code.fill.is_some()), (Type::Mono, true));
    assert!(look(&blocks, "old").struck && !look(&blocks, " now, ").struck);
    assert!(look(&blocks, " three").slant && !look(&blocks, " and ").slant);
    let link = look(&blocks, "it");
    assert_eq!((link.color, link.underline), (c.accent, Some(c.accent)));
    let blocks = reader("Take ==the **left** door== now, not `==a==`.");
    assert_eq!(shown(&blocks), ["Take ==the left door== now, not ==a==."]);
    for words in ["the ", "left", " door"] {
        assert_eq!(look(&blocks, words).fill, Some(c.highlight), "{words}");
    }
    assert_eq!(look(&blocks, "==").color, c.faint);
    assert!(look(&blocks, "Take ").fill.is_none() && look(&blocks, "==a==").color != c.faint);
    let index = ContentIndex::load(&[], None).unwrap();
    let inputs = Inputs {
        index: Some(&index),
        ..Inputs::default()
    };
    let blocks = read("The way: ![[map.png]]", inputs).blocks;
    let lost = look(&blocks, "(Image not found: map.png)");
    assert_eq!(lost.color, c.muted, "these are not the DM's words");
    // A name in a table is plain: its line shows on hover and focus.
    let blocks = reader("| Post |\n| --- |\n| [Gate](https://a.example) |");
    let [Block::Table(table)] = &blocks[..] else {
        panic!("one table: {blocks:?}")
    };
    let cell = &table.rows[1][0];
    let link = cell.words.looks[0].1;
    assert_eq!((link.color, link.underline), (c.text, None));
    assert_eq!(cell.links.len(), 1);
    for note in ["***dusk***", "**_dusk_**", "> **dusk**"] {
        let look = look(&reader(note), "dusk");
        assert_eq!((look.role, look.slant), (Type::ProseStrong, true), "{note}");
    }
    let blocks = reader("| Post | Signal |\n| --- | --- |\n| North ***gate*** | wait |");
    let [Block::Table(table)] = &blocks[..] else {
        panic!("one table: {blocks:?}")
    };
    let gate = table.rows[1][0].words.looks.last().unwrap().1;
    let wait = table.rows[1][1].words.looks[0].1;
    assert_eq!((gate.role, gate.slant), (Type::StatLabel, true));
    assert_eq!((wait.role, wait.slant), (Type::Stat, false));
    let blocks = reader("| Post | Signal |\n| --- | --- |\n| ==North== gate | `==wait==` |");
    let [Block::Table(table)] = &blocks[..] else {
        panic!("one table: {blocks:?}")
    };
    let cell = |at: usize| {
        let words = &table.rows[1][at].words;
        let looks = words.looks.iter();
        let part = |(range, look): &(std::ops::Range<usize>, Look)| {
            (&words.text[range.clone()], look.fill)
        };
        looks.map(part).collect::<Vec<_>>()
    };
    let ground = Some(c.highlight);
    let north = [
        ("==", ground),
        ("North", ground),
        ("==", ground),
        (" gate", None),
    ];
    assert_eq!(cell(0), north);
    let marked = |at: usize| cell(at).iter().any(|(_, fill)| *fill == ground);
    assert!(!marked(1), "code keeps its signs");
    let heading = look(&reader("# Say `==wait==`"), "==wait==");
    assert_ne!(heading.fill, ground, "also in a heading");
    // A linked image with a local copy shows in place, without its brackets.
    let art = |url: &str| (url == "https://a/map.png").then(|| PathBuf::from("map.png"));
    for (note, expected) in [
        (
            "*The keep* ([image](https://a/map.png))",
            &["1 figures: The keep ", "The keep "][..],
        ),
        (
            "*A map* ([image](https://a/lost.png)).",
            &["A map (<image>)."],
        ),
    ] {
        let read = read(
            note,
            Inputs {
                art: Some(&art),
                ..Inputs::default()
            },
        );
        assert_eq!(shown(&read.blocks), expected);
        if let Block::Figures(figures, _) = &read.blocks[0] {
            assert_eq!(Some(figures[0].control), note.find("[image"));
        }
    }
}

#[test]
fn a_paragraph_that_is_only_an_embed_draws_the_note() {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its campaign's notes in a temporary folder"
    )]
    let temp = tempfile::tempdir().unwrap();
    for (path, words) in [
        (
            "Ferry.md",
            "# Ferry\n\nIt crosses at dawn.\n\n## Guards\n\nTwo guards.\n",
        ),
        ("Places/Twin.md", "# Twin\n\nNear.\n"),
        ("NPCs/Twin.md", "# Twin\n\nFar.\n"),
        ("Loop.md", "# Loop\n\n![[Self]]\n"),
        ("Self.md", "# Self\n\n![[Self]]\n"),
    ] {
        let file = temp.path().join(path);
        splat_campaign::file_batch::outside::create(file, words).unwrap();
    }
    let id = uuid::Uuid::new_v4();
    let campaign = crate::persistence::Campaign::local(id, "Test", temp.path());
    let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
    let [me, top] = ["Self.md", "Loop.md"].map(crate::world::note_id);
    let ferry = "embed Ferry: It crosses at dawn.\n\n## Guards\n\nTwo guards.";
    let last = [top; embed::DEPTH];
    let deep = [top; embed::DEPTH + 1];
    let plain = Source::Tracked;
    for (source, note, chain, expected) in [
        (plain, "![[Ferry]]", Some(&[top][..]), ferry),
        (Source::Visual, "![[Ferry]]", Some(&[top]), ferry),
        (plain, "![[Ferry]]", Some(&last), ferry),
        (
            plain,
            "![[Ferry#Guards|them]]",
            Some(&[top]),
            "embed Ferry · Guards: Two guards.",
        ),
        (
            plain,
            "![[Ferry#Nowhere]]",
            Some(&[top]),
            "Ferry has no heading “Nowhere”",
        ),
        (
            plain,
            "![[Nobody]]",
            Some(&[top]),
            "No note is named Nobody",
        ),
        (plain, "![[Twin]]", Some(&[top]), "2 notes are named Twin"),
        (plain, "![[Self]]", Some(&[me]), "This note embeds itself"),
        (plain, "![[Loop]]", Some(&[top, me]), "already shown"),
        // Too deep, among words, in a list or with no chain, it is a link.
        (plain, "![[Ferry]]", Some(&deep), "<Ferry>"),
        (
            plain,
            "See ![[Ferry]] at dawn.",
            Some(&[top]),
            "See <Ferry> at dawn.",
        ),
        (plain, "- ![[Ferry]]", Some(&[top]), "[•]<Ferry>"),
        (plain, "![[Ferry]]", None, "<Ferry>"),
    ] {
        let from = chain.and_then(|chain| index.position(*chain.last()?));
        let from = from.map(|at| crate::lookup::NoteFile::of(&index.items[at].entry));
        let read = read(
            note,
            Inputs {
                index: Some(&index),
                from: from.as_ref(),
                embeds: chain,
                source,
                ..Inputs::default()
            },
        );
        let shown = shown(&read.blocks).join(" / ");
        assert!(shown.contains(expected), "{note}: {shown}");
        let edit = matches!(&read.blocks[0], Block::Embed(embed)
            if embed.edit.as_ref().is_some_and(|at| &note[at.clone()] == "Ferry"));
        assert_eq!(edit, source == Source::Visual, "{note}");
    }
}
