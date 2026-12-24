use super::*;

const REFUSED: &str = "refused";

/// Each block has its comments as `# c1`, `# c2`. Each row has the new value and the block then.
const TABLE: &[(&str, &[(&str, &str)])] = &[
    // A simple value.
    (
        "a: 1 # c1\nb: two\n",
        &[
            ("{a: 1, b: two}", "a: 1 # c1\nb: two\n"),
            ("{a: 9, b: two}", "a: 9 # c1\nb: two\n"),
            ("{a: 1, b: two, c: 3}", "a: 1 # c1\nb: two\nc: 3\n"),
            ("{a: 1}", "a: 1 # c1\n"),
            ("{b: two}", REFUSED),
            ("{b: two, a: 1}", "a: 1 # c1\nb: two\n"),
            ("{a: [x, y], b: two}", "a: # c1\n- x\n- y\nb: two\n"),
            ("{a: {k: v}, b: two}", "a: # c1\n  k: v\nb: two\n"),
            ("{a: \"x\\ny\", b: two}", "a: |- # c1\n  x\n  y\nb: two\n"),
            ("[1]", REFUSED),
        ],
    ),
    // A quoted value and a key with a `#`, and a key with a colon.
    (
        "'k #1':   'sour #1'   # c1\n\"x: y\": \"#2\"\n",
        &[
            (
                "{'k #1': 'sour #1', 'x: y': new}",
                "'k #1':   'sour #1'   # c1\n\"x: y\": new\n",
            ),
            (
                "{'k #1': 'sweet #3', 'x: y': '#2'}",
                "'k #1':   'sweet #3'   # c1\n\"x: y\": \"#2\"\n",
            ),
            ("{'x: y': '#2'}", REFUSED),
        ],
    ),
    // A value with the words that mark the comments while they are read.
    (
        "a: b#x1y # c1\nb: 2 # c2\n",
        &[("{a: 'b#x1y', b: 3}", "a: b#x1y # c1\nb: 3 # c2\n")],
    ),
    // Block text with a line that starts with `#`.
    (
        "text: |\n  # A heading\n  words\n\n# c1\nb: 1 # c2\n",
        &[
            (
                "{text: \"# A heading\\nwords\\n\", b: 2}",
                "text: |\n  # A heading\n  words\n\n# c1\nb: 2 # c2\n",
            ),
            ("{text: short, b: 1}", "text: short\n\n# c1\nb: 1 # c2\n"),
            ("{b: 1}", "\n# c1\nb: 1 # c2\n"),
        ],
    ),
    // A mapping, with a comment on its key, inside it and beside a value.
    (
        "m: # c1\n  x: 1\n  # c2\n  y: 2 # c3\nz: 0\n",
        &[
            (
                "{m: {x: 5, y: 2}, z: 0}",
                "m: # c1\n  x: 5\n  # c2\n  y: 2 # c3\nz: 0\n",
            ),
            (
                "{m: {x: 1, y: 2, w: 3}, z: 0}",
                "m: # c1\n  x: 1\n  # c2\n  y: 2 # c3\n  w: 3\nz: 0\n",
            ),
            ("{m: {y: 2}, z: 0}", "m: # c1\n  # c2\n  y: 2 # c3\nz: 0\n"),
            ("{m: {x: 1}, z: 0}", REFUSED),
            ("{m: {}, z: 0}", REFUSED),
            ("{m: 4, z: 0}", REFUSED),
            ("{z: 0}", REFUSED),
        ],
    ),
    (
        "m: # c1\n  x: 1\n  # c2\nz: 0\n",
        &[
            ("{m: {}, z: 0}", "m: {} # c1\n  # c2\nz: 0\n"),
            ("{m: 4, z: 0}", "m: 4 # c1\n  # c2\nz: 0\n"),
            ("{m: [q], z: 0}", "m: # c1\n- q\n  # c2\nz: 0\n"),
            ("{z: 0}", REFUSED),
        ],
    ),
    // A list with `id`: a row is the same one while its `id` stays.
    (
        "l:\n# c1\n- id: a # c2\n  n: 1\n- id: b\n  n: 2 # c3\n# c4\n- id: c\n",
        &[
            (
                "{l: [{id: a, n: 9}, {id: b, n: 2}, {id: c}]}",
                "l:\n# c1\n- id: a # c2\n  n: 9\n- id: b\n  n: 2 # c3\n# c4\n- id: c\n",
            ),
            (
                "{l: [{id: b, n: 7}, {id: c}, {id: a, n: 1}]}",
                "l:\n- id: b\n  n: 7 # c3\n# c4\n- id: c\n# c1\n- id: a # c2\n  n: 1\n",
            ),
            (
                "{l: [{id: a, n: 1}, {id: b, n: 2}]}",
                "l:\n# c1\n- id: a # c2\n  n: 1\n- id: b\n  n: 2 # c3\n# c4\n",
            ),
            (
                "{l: [{id: a, n: 1}, {id: b, n: 2}, {id: c}, {id: d}]}",
                "l:\n# c1\n- id: a # c2\n  n: 1\n- id: b\n  n: 2 # c3\n# c4\n- id: c\n- id: d\n",
            ),
            ("{l: [{id: x, n: 1}, {id: b, n: 2}, {id: c}]}", REFUSED),
            ("{l: [{id: b, n: 2}, {id: c}]}", REFUSED),
            ("{l: []}", REFUSED),
        ],
    ),
    // A list by value, with equal rows.
    (
        "- x # c1\n- y\n- x\n- z # c2\n",
        &[
            ("[x, y, x, z]", "- x # c1\n- y\n- x\n- z # c2\n"),
            ("[z, x, w]", "- z # c2\n- x # c1\n- w\n"),
            ("[y, x, z]", "- y\n- x # c1\n- z # c2\n"),
            ("[x, y, x, q]", "- x # c1\n- y\n- x\n- q # c2\n"),
            ("[]", REFUSED),
            ("{x: 1}", REFUSED),
        ],
    ),
    // Rows that are mappings with no `id`: the one at its place, while the list keeps its length.
    (
        "- name: Fighter # c1\n  level: 3\n- name: Bard\n",
        &[
            (
                "[{name: Fighter, level: 4}, {name: Bard}]",
                "- name: Fighter # c1\n  level: 4\n- name: Bard\n",
            ),
            ("[{name: Bard}]", REFUSED),
            (
                "[{name: Fighter, level: 3}]",
                "- name: Fighter # c1\n  level: 3\n",
            ),
        ],
    ),
    // Values in brackets, on one line and over several lines.
    (
        "l: [x, y] # c1\nm: {a: 1} # c2\n",
        &[
            ("{l: [x], m: {a: 1}}", "l: # c1\n- x\nm: {a: 1} # c2\n"),
            (
                "{l: [x, y], m: {a: 1, b: 2}}",
                "l: [x, y] # c1\nm: # c2\n  a: 1\n  b: 2\n",
            ),
            ("{l: [], m: {}}", "l: [] # c1\nm: {} # c2\n"),
        ],
    ),
    (
        "l: [\n  x, # c1\n  y\n]\nm: 1\n",
        &[
            ("{l: [x, y], m: 2}", "l: [\n  x, # c1\n  y\n]\nm: 2\n"),
            ("{l: [x], m: 1}", REFUSED),
        ],
    ),
    (
        "l: {\n  # c1\n  x: 1\n}\n",
        &[("{l: {x: 2}}", "l:\n  x: 2\n  # c1\n")],
    ),
    (
        "- {id: a, n: 1} # c1\n- {id: b}\n",
        &[(
            "[{id: a, n: 2}, {id: b}]",
            "- id: a # c1\n  n: 2\n- {id: b}\n",
        )],
    ),
    // The lines above a row, of a row that changes and of one that goes.
    (
        "# c1\n- Bram\n# c2\n- Kell\n",
        &[
            ("[Brum, Kell]", "# c1\n- Brum\n# c2\n- Kell\n"),
            ("[Kell]", "# c1\n# c2\n- Kell\n"),
            ("[Bram]", "# c1\n- Bram\n# c2\n"),
        ],
    ),
    (
        "- key: a # c1\n  n: 1\n- key: b\n",
        &[(
            "[{key: b}, {key: a, n: 2}]",
            "- key: b\n- key: a # c1\n  n: 2\n",
        )],
    ),
    (
        "a:\t1 # c1\nb: 2\n",
        &[("{a: 9, b: 2}", "a:\t9 # c1\nb: 2\n")],
    ),
    // The comment would be a part of the new value, or the value would go with the rows.
    ("k: 1\n  # c1\n", &[("{k: \"n\\nm\\n\"}", REFUSED)]),
    ("- x\n# c1\n", &[("[]", "[]\n# c1\n")]),
    ("{a: 1, b: 2} # c1\n", &[("{a: 1}", REFUSED)]),
    ("# c1\n{a: 1, b: 2}\n", &[("{a: 1}", "a: 1\n# c1\n")]),
];

fn value(yaml: &str) -> Value {
    serde_yaml_ng::from_str(yaml).unwrap()
}

#[test]
fn a_change_keeps_each_comment_or_writes_nothing() {
    for (old, rows) in TABLE {
        for (new, then) in *rows {
            let got = edit("splat_x", old, &value(new));
            match got {
                Err(why) => {
                    assert_eq!(*then, REFUSED, "{old}{new}: {why}");
                    assert!(why.starts_with("splat_x has a comment"), "{why}");
                }
                Ok(lines) => assert_eq!(text(old, &lines.unwrap()), *then, "{old}{new}"),
            }
        }
    }
    // Each block with each value of the table. The marks are counted without the reader.
    let values = TABLE.iter().flat_map(|(old, rows)| {
        let rows = rows.iter().map(|(new, _)| value(new));
        rows.chain([value(old), Value::Null])
    });
    let values: Vec<Value> = values.collect();
    for (old, _) in TABLE {
        for new in &values {
            let Ok(lines) = edit("splat_x", old, new) else {
                continue;
            };
            let after = text(old, &lines.expect("the block has a comment"));
            for mark in ["# c1", "# c2", "# c3", "# c4"] {
                assert_eq!(
                    after.matches(mark).count(),
                    old.matches(mark).count(),
                    "{old}{after}"
                );
            }
            assert_eq!(value(&after), *new, "{old}{after}");
        }
    }
}

#[test]
fn a_block_without_a_comment_is_the_callers_and_a_strange_mark_is_refused() {
    for old in [
        "a: 1\n",
        "a: 'x # y'\n",
        "'#k': |\n  # words\n  ## more\n",
        "",
        "a: b#c\n",
        "a: \"\\x23\"\n",
    ] {
        assert!(
            edit("splat_x", old, &value("{a: 2}")).unwrap().is_none(),
            "{old}"
        );
    }
    // One mark comes from an escape, and one is in a word that is there two times.
    for old in ["a: \"\\x23\"\nb: 1 # c1\n", "a: &x 'p # q'\nb: *x\n"] {
        let same = edit("splat_x", old, &value(old)).unwrap().unwrap();
        assert_eq!(text(old, &same), *old, "the same value again");
        let why = edit("splat_x", old, &value("{a: 2}")).unwrap_err();
        assert!(why.contains("Make this change in the file."), "{why}");
    }
    // A line end at the end of the block would be a part of the text.
    let open = "- x # c1\n- |\n  y";
    assert!(edit("splat_x", open, &value(open)).is_err());
    let beside = edit("splat_x", "a: 1 # mine\n", &value("{}")).unwrap_err();
    assert_eq!(
        beside,
        "splat_x has a comment that Splat cannot keep: “# mine”. Put the comment on a line of its own, then try again. The file is unchanged."
    );
}

/// A read of the block for each `#` took 13 seconds here.
#[test]
fn a_long_block_is_read_a_few_times() {
    let row = |n: usize| format!("- id: c-{n} # mine {n}\n  why: 'row #{n}'\n");
    let old: String = (0..3000).map(row).collect();
    assert_eq!(comments(&old).len(), 3000);
    let mut new = value(&old);
    new[7]["why"] = "other".into();
    let after = text(&old, &edit("splat_x", &old, &new).unwrap().unwrap());
    assert_eq!(after, old.replacen("'row #7'", "other", 1));
}
