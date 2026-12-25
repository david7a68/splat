use super::*;
use proptest::prelude::*;
use samples::{any_words, boundary};

pub(crate) use splat_content_ui::note_editor::samples;

proptest! {
    #[test]
    fn every_key_and_drag_ends(words in any_words(), a in any::<usize>(), b in any::<usize>()) {
        use MarkdownKey::*;
        let (a, b) = (boundary(&words, a), boundary(&words, b));
        let range = a.min(b)..a.max(b);
        let grown = select_drawn(&words, range.clone(), &[]);
        prop_assert!(grown.start <= range.start && range.end <= grown.end);
        prop_assert!(words.get(grown.clone()).is_some());
        prop_assert_eq!(select_drawn(&words, grown.clone(), &[]), grown);
        for key in [Enter, Strong, Emphasis, Nest, Unnest] {
            if let Some(made) = propose(key, &words, Selection::of(range.clone(), false), None) {
                let mut new = words.clone();
                new.replace_range(made.edit.range, &made.edit.text);
                prop_assert!(new.get(made.edit.after.range()).is_some());
            }
        }
    }
}

/// The words from the first `¦` to the last are the drag, and it takes `taken`.
#[test]
fn a_drag_takes_each_drawn_construct_whole() {
    for (marked, taken) in [
        (
            "Go ¦***deep [m¦ap](url) in*** now",
            "***deep [map](url) in***",
        ),
        ("A ¦[ma¦p][path]\n\n[path]: /dest", "[map][path]"),
        (
            "¦Meet [[R¦eed Ferry|the ferry]]",
            "Meet [[Reed Ferry|the ferry]]",
        ),
        ("A ¦[![b¦oat](b.png)](/boats)", "[![boat](b.png)](/boats)"),
        ("See [the f¦or¦d](a.md)", "or"),
        ("Code `x *¦* y` h¦ere", "`x ** y` h"),
        ("| A |\n|---|\n| ~~m¦a¦p~~ |", "| ~~map~~ |"),
        ("Be¦fore\n\n<d¦iv>\nb\n</div>", "fore\n\n<div>\nb\n</div>"),
        ("# O¦ak\n\n- [ ] G¦o", "ak\n\n- [ ] G"),
    ] {
        let words = marked.replace('¦', "");
        let start = marked.find('¦').unwrap();
        let end = marked.rfind('¦').unwrap() - '¦'.len_utf8();
        assert_eq!(&words[select_drawn(&words, start..end, &[])], taken);
    }
}
