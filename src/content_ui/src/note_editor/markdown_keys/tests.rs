use super::*;
use proptest::prelude::*;
use samples::{any_words, boundary};

pub(crate) mod samples;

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
            if let Some(made) = markdown_key(key, &words, range.clone(), false) {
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

#[test]
fn a_url_over_words_links_them() {
    let link = |words: &str, selected: &str, pasted: &str| {
        let start = words.find(selected).unwrap();
        let proposal = link_over(words, start..start + selected.len(), false, pasted)?;
        Some(words.replacen(selected, &proposal.edit.text, 1))
    };
    let url = "https://w.example/Gate_(ruin)";
    let made = link("The gate.", "gate", &format!(" {url} "));
    assert_eq!(made.unwrap(), format!("The [gate](<{url}>)."));
    assert!(link("A %% secret %% gate here.", "gate", url).is_some());
    for (words, selected, pasted) in [
        ("The gate.", "gate", "see https://example.com"),
        ("The gate.", "", url),
        ("The gate.", "gate", "mailto:dm@example.com"),
        ("The gate.", "gate", "HTTPS://example.com"),
        ("The gate.", "gate", "https://example.com/<a>"),
        ("The gate.", "gate", "日本語のurl"),
        ("A %% secret gate %% here.", "gate", url),
        ("The\ngate.", "The\ngate", url),
        ("```\nthe gate\n```", "the gate", url),
    ] {
        assert_eq!(link(words, selected, pasted), None, "{pasted} on {words}");
    }
}
