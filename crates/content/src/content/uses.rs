//! What a note uses: the entries that its visible links and embeds can open, and the entries
//! its reference fields name. A folder reading keeps each file's uses and an index of them by
//! target (`Folder::users`), so "which notes use this entry" reads the index, never the notes.
use super::links::{LinkText, NOTE_LINK, RelativePath, names_of};
use super::{Entry, Reference, Requirements, required_references};
use serde_yaml_ng::Value;
use uuid::Uuid;

/// What a link or a field can name: an entry's id, its key as written, or a name in lower
/// case (an entry's name, file name, path or alias).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum UseTarget {
    Id(Uuid),
    Key(String),
    Name(String),
    /// Any entry: a note whose requirements cannot be read (`Requirements::Unknown`), or a
    /// Splat note that does not parse, may require anything.
    Anything,
}

impl UseTarget {
    pub fn of_reference(reference: &Reference) -> Self {
        match reference {
            Reference::Id(id) => Self::Id(*id),
            Reference::Key(key) => Self::Key(key.clone()),
        }
    }

    /// What a link's target can open, read by the one link rule (`links::LinkText`): an id;
    /// else a key as written, then a name, file name or path in any case. A link to a heading
    /// of its own note (`[[#Ford]]`) names no other entry. Which of them the link opens is
    /// `links::leads`; the index keeps each, so a question about one entry reads only its own.
    /// A link with a `#` may name a note whose name holds the `#` (`links::leads_to`): it
    /// counts both that whole name and the note before the `#`.
    pub fn of_link(target: &str) -> Vec<Self> {
        let link = LinkText::of(target);
        // A Timeline event's link names no entry (`LinkText::event`).
        if link.event().is_some() {
            return Vec::new();
        }
        let (Some(exact), Some(lower)) = (link.exact(), link.lower()) else {
            return Vec::new();
        };
        let mut targets = match exact {
            Reference::Id(id) => vec![Self::Id(id)],
            Reference::Key(key) => vec![Self::Key(key), Self::Name(lower)],
        };
        if link.heading.is_some()
            && let Some(whole) = LinkText::whole(target).lower()
        {
            targets.push(Self::Name(whole));
        }
        targets
    }

    /// A relative wiki link names only the file at the resolved path.
    /// Its heading and display words do not name other notes.
    fn in_folder(target: &str, folder: &str) -> Vec<Self> {
        if let Some(link) = RelativePath::wiki(LinkText::of(target).name) {
            return link
                .placed(folder)
                .into_iter()
                .map(|path| Self::Name(super::links::fold(&path)))
                .collect();
        }
        Self::of_link(target)
    }

    /// Every target that opens `entry`: its id, its key, and its names (`links::names_of`).
    pub fn of_entry(entry: &Entry) -> Vec<Self> {
        let mut targets = vec![Self::Id(entry.id)];
        targets.extend(entry.key.clone().map(Self::Key));
        targets.extend(names_of(entry).into_iter().map(Self::Name));
        targets
    }
}

/// World properties which accept a bare name, id or key as well as a wiki link.
/// Text such as an occupation is never a reference just because a note has that name.
pub fn world_references(world: &Value) -> impl Iterator<Item = &Value> {
    super::formats::WORLD_REFERENCES
        .into_iter()
        .filter_map(move |key| world.get(key))
        .chain(
            super::formats::WORLD_LISTS
                .iter()
                .filter_map(move |&key| world.get(key)?.as_sequence())
                .flatten(),
        )
}

/// The readable text of a World reference. A stored id or key can accompany a link.
pub fn world_targets(value: &Value) -> Vec<UseTarget> {
    world_targets_in(value, "")
}

fn world_targets_in(value: &Value, folder: &str) -> Vec<UseTarget> {
    let mut targets = Vec::new();
    if let Some(raw) = value.as_str().or_else(|| value.get("link")?.as_str()) {
        let inside = raw
            .strip_prefix("[[")
            .and_then(|link| link.strip_suffix("]]"));
        targets.extend(UseTarget::in_folder(inside.unwrap_or(raw), folder));
    }
    if let Some(id) = value
        .get("id")
        .and_then(Value::as_str)
        .and_then(|id| Uuid::parse_str(id).ok())
    {
        targets.push(UseTarget::Id(id));
    }
    if let Some(key) = value.get("key").and_then(Value::as_str) {
        targets.push(UseTarget::Key(key.into()));
    }
    targets
}

/// The targets of a file's text: its visible links and embeds (outside code and outside
/// `%%` and `<!-- -->` comments, which the reader hides), its relative Markdown links read from
/// `folder` (the file's folder, from the campaign's root) by `links::RelativePath`, and, for a
/// note, its reference fields as written.
pub fn of_file(text: &str, folder: &str, entry: Option<&Entry>) -> Vec<UseTarget> {
    let mut targets: Vec<UseTarget> = visible_links(text)
        .iter()
        .flat_map(|target| UseTarget::in_folder(target, folder))
        .collect();
    let mut destinations = markdown_destinations(text);
    // The reader also accepts whitespace, balanced parentheses and
    // reference-style links. A definition alone is not a use.
    if text.contains("]:") || text.contains("](") {
        use pulldown_cmark::{Event, Parser, Tag};
        destinations.extend(
            Parser::new(&without_comments(text)).filter_map(|event| match event {
                Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                    Some(dest_url.into_string())
                }
                _ => None,
            }),
        );
    }
    for destination in destinations {
        if let Some(note) = destination.strip_prefix(NOTE_LINK) {
            targets.extend(UseTarget::in_folder(note, folder));
            continue;
        }
        let Some(link) = RelativePath::of(&destination) else {
            continue;
        };
        // The note at the place it gives; else, unless it starts with `./` or `../`, the note
        // at that path from the root, or a name. Each may be the one, so each counts.
        targets.extend(
            link.placed(folder)
                .map(|placed| UseTarget::Name(placed.to_lowercase())),
        );
        if !link.only_placed() {
            targets.extend(UseTarget::of_link(&link.path));
        }
    }
    match entry.map(required_references) {
        Some(Requirements::Known(references)) => {
            targets.extend(references.iter().map(UseTarget::of_reference));
        }
        Some(Requirements::Unknown(_)) => targets.push(UseTarget::Anything),
        None => {}
    }
    if let Some(entry) = entry
        && let Some(world) = entry.fields.get("splat_world")
    {
        let folder = entry.path.rsplit_once('/').map_or("", |(folder, _)| folder);
        targets.extend(world_references(world).flat_map(|value| world_targets_in(value, folder)));
        // A YAML value can spell a link with escapes, invisible to the raw text scan.
        if let Some(relationships) = world.get("relationships").and_then(Value::as_sequence) {
            for words in relationships.iter().filter_map(Value::as_str) {
                for (_, inside) in link_spans(words, "[[") {
                    targets.extend(UseTarget::in_folder(inside, folder));
                }
            }
        }
    }
    targets.sort_unstable();
    targets.dedup();
    targets
}

/// The byte range and inner text of each closed wiki link, in source order.
/// `opening` is `[[` for ordinary links, or a specific opening such as `[[Timeline#^`.
/// An unfinished link and the text after its opening stay outside the returned ranges.
pub fn link_spans<'a>(
    text: &'a str,
    opening: &'static str,
) -> impl Iterator<Item = (std::ops::Range<usize>, &'a str)> {
    let mut from = 0;
    std::iter::from_fn(move || {
        let start = from + text[from..].find(opening)?;
        let inner = start + opening.len();
        let end = inner + text[inner..].find("]]")?;
        from = end + 2;
        Some((start..from, &text[inner..end]))
    })
}

/// Copy the text around its links exactly. Each complete link supplies its own replacement.
pub fn map_link_words<'a>(text: &'a str, words: impl Fn(&'a str) -> &'a str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (range, inner) in link_spans(text, "[[") {
        out.push_str(&text[from..range.start]);
        out.push_str(words(inner));
        from = range.end;
    }
    out.push_str(&text[from..]);
    out
}

/// Each part of `text` a reader shows as text: outside fenced and inline code, and outside
/// comments.
fn visible_parts(text: &str, mut each: impl FnMut(&str)) {
    let text = without_comments(text);
    let mut fence = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        for part in line.split('`').step_by(2) {
            each(part);
        }
    }
}

/// The targets of the `[[links]]` and `![[embeds]]` a reader shows: outside fenced and inline
/// code, and outside comments.
pub fn visible_links(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    visible_parts(text, |part| {
        for (_, inner) in link_spans(part, "[[") {
            let target = inner.split('|').next().unwrap_or("");
            let target = target.trim_end_matches('\\').trim();
            if !target.is_empty() {
                found.push(target.to_owned());
            }
        }
    });
    found
}

/// The destinations of the Markdown links a reader shows (`[words](destination)`, and
/// `<destination>` for one with spaces), as written.
pub fn markdown_destinations(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    visible_parts(text, |part| {
        let mut rest = part;
        while let Some(start) = rest.find("](") {
            let inner = &rest[start + 2..];
            let (destination, end) = match inner.strip_prefix('<') {
                Some(angled) => match angled.find('>') {
                    Some(end) => (&angled[..end], end + 2),
                    None => break,
                },
                None => {
                    let end = inner.find([')', ' ', '\t']).unwrap_or(inner.len());
                    (&inner[..end], end)
                }
            };
            if !destination.is_empty() {
                found.push(destination.to_owned());
            }
            rest = &inner[end..];
        }
    });
    found
}

/// The visible note text after removing Obsidian and HTML comments.
pub fn without_comments(text: &str) -> String {
    without(&without(text, "%%", "%%"), "<!--", "-->")
}

/// `text` without each span from `open` to `close`. An open span runs to the end.
fn without(text: &str, open: &str, close: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(open) {
        output.push_str(&rest[..start]);
        match rest[start + open.len()..].find(close) {
            Some(end) => rest = &rest[start + open.len() + end + close.len()..],
            None => {
                rest = "";
                break;
            }
        }
    }
    output.push_str(rest);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_hidden_link_is_no_use() {
        let id = Uuid::from_u128(7);
        let text = format!(
            "See [[Cinder Wolf]] and ![[wolf den#Map]].\n\
             %% [[Hidden Wolf]] %%\n<!-- [[Old Wolf]] -->\n\
             `[[Code Wolf]]`\n```\n[[Fenced Wolf]]\n```\n\
             [[{id}|by id]] [[srd:creatures/ash_wraith|by key]] [[#Own heading]]\n\
             [[Timeline#^t-1|Storm]]\n"
        );
        let names = visible_links(&text);
        assert_eq!(
            names,
            [
                "Cinder Wolf",
                "wolf den#Map",
                id.to_string().as_str(),
                "srd:creatures/ash_wraith",
                "#Own heading",
                "Timeline#^t-1"
            ]
        );
        let targets = of_file(&text, "", None);
        assert!(targets.contains(&UseTarget::Id(id)));
        assert!(targets.contains(&UseTarget::Key("srd:creatures/ash_wraith".into())));
        assert!(targets.contains(&UseTarget::Name("cinder wolf".into())));
        assert!(targets.contains(&UseTarget::Name("wolf den".into())));
        // A `#` may be part of a note's name (`links::leads_to`): the whole words count too.
        assert!(targets.contains(&UseTarget::Name("wolf den#map".into())));
        assert!(!targets.contains(&UseTarget::Name("hidden wolf".into())));
        // A Timeline event's link names no note, not even one named Timeline.
        assert!(
            !targets.contains(&UseTarget::Name("timeline".into())),
            "an event's link is no use of a note named Timeline"
        );
        assert_eq!(targets.len(), 8, "{targets:?}");
        let targets = of_file(
            "[by name](<splat-note:Ash Wolf>) and [by file][den].\n\n[den]: ../Caves/Den.md\n[secret]: ../Hidden.md",
            "Hills",
            None,
        );
        assert!(targets.contains(&UseTarget::Name("ash wolf".into())));
        assert!(targets.contains(&UseTarget::Name("caves/den".into())));
        assert!(!targets.contains(&UseTarget::Name("hidden".into())));
        let targets = of_file(
            "[[../Places/Old Ford#^ford|crossing]] ![[./Guard.md]] [[../../Outside]]",
            "Notes",
            None,
        );
        assert_eq!(
            targets,
            [
                UseTarget::Name("notes/guard".into()),
                UseTarget::Name("places/old ford".into())
            ]
        );
    }
}
