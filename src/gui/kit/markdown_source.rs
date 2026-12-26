//! Markdown source styled where it is typed, and its keys in a plain source field.
use super::markdown::{link_index_of, relative_note};
use crate::gui::theme::{HAIRLINE_WIDTH, Type, TypeFace, colors};
use crate::lookup::{MISSING_LINK, NoteFile, WikiLink};
use crate::markdown_view::LinkTarget;
use gpui::{App, HighlightStyle, KeyBinding, StrikethroughStyle, UnderlineStyle, px};
use gpui_component::input::{self as library, TextDecoration};
use pulldown_cmark::{Event, LinkType, Tag};
use splat_content::content::source_events;
use splat_content_ui::markdown_source::{Look, Role, source_looks};
use splat_content_ui::note_editor::addresses::with_addresses;
use std::ops::Range;

pub(crate) struct SourceStyle {
    pub(crate) skip_spelling: Vec<Range<usize>>,
    /// The base face for text outside a code run.
    pub(crate) prose: Type,
    pub(crate) decorations: Vec<TextDecoration>,
}

/// The links as written: a relative path is resolved at the press.
fn links(text: &str) -> impl Iterator<Item = (Range<usize>, LinkTarget)> {
    let events = with_addresses(text, source_events(text)).into_iter();
    events.filter_map(move |(event, range)| {
        let (link_type, dest) = match event {
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => (link_type, dest_url),
            _ => return None,
        };
        let target = if matches!(link_type, LinkType::WikiLink { .. }) {
            let (_, _, note, _) = crate::world::each_link(&text[range.clone()]).pop()?;
            LinkTarget::Note(note)
        } else {
            LinkTarget::from_destination(&dest).or_else(|| LinkTarget::relative(&dest))?
        };
        Some((range, target))
    })
}

pub(super) fn written_target(text: &str, at: usize) -> Option<LinkTarget> {
    let (_, target) = links(text).find(|(range, _)| range.contains(&at))?;
    Some(target)
}

/// A source input never rolls dice.
pub(crate) fn link_ranges(text: &str) -> impl Iterator<Item = (Range<usize>, LinkTarget)> {
    links(text).filter(|(_, target)| !matches!(target, LinkTarget::Roll(_)))
}

pub(crate) fn link_at(
    text: &str,
    at: usize,
    from: Option<&NoteFile>,
    cx: &App,
) -> Option<LinkTarget> {
    resolve(written_target(text, at)?, from, cx)
}

/// The target as the Reader finds it from the note `from`.
pub(super) fn resolve(link: LinkTarget, from: Option<&NoteFile>, cx: &App) -> Option<LinkTarget> {
    let index = link_index_of(cx);
    if let LinkTarget::Note(target) = &link
        && WikiLink::attachment(target, index.as_deref(), from)
    {
        return None;
    }
    let (LinkTarget::Relative(path), Some(index)) = (&link, index) else {
        return Some(link);
    };
    let destination = relative_note(path, &index, from)?;
    match destination.strip_prefix(MISSING_LINK) {
        Some(name) => Some(LinkTarget::Missing(name.to_owned())),
        None => LinkTarget::from_destination(&destination),
    }
}

pub(super) fn decoration(look: Look) -> (Option<Type>, HighlightStyle) {
    let c = colors();
    let face = match look.role {
        Role::Prose => None,
        Role::Strong | Role::StrongItalic | Role::Heading => Some(Type::ProseStrong),
        Role::Italic => Some(Type::ProseItalic),
        Role::InlineCode | Role::CodeBlock => Some(Type::Mono),
    };
    let faint = look.markup || look.folded;
    let italic = matches!(look.role, Role::Italic | Role::StrongItalic);
    let style = HighlightStyle {
        color: faint.then_some(c.faint).or(look.link.then_some(c.accent)),
        font_family: (face == Some(Type::Mono)).then(|| Type::Mono.family_name()),
        font_weight: face.map(|face| face.weight()),
        font_style: italic.then(|| Type::ProseItalic.style()),
        background_color: (look.role == Role::InlineCode && !look.markup)
            .then_some(c.hover)
            .or(look.highlight.then_some(c.highlight)),
        strikethrough: (look.struck && !look.markup).then(|| StrikethroughStyle {
            thickness: px(1.0),
            color: Some(c.text),
        }),
        ..HighlightStyle::default()
    };
    (face, style)
}

/// The look of the words of a link in formatted text, for a note that is there or is `missing`.
pub(super) fn link_words(style: &mut HighlightStyle, missing: bool) {
    let c = colors();
    if missing {
        style.color = Some(c.muted);
    } else {
        style.underline = Some(UnderlineStyle {
            thickness: HAIRLINE_WIDTH,
            color: Some(c.accent),
            wavy: false,
        });
    }
}

pub(super) fn skip_spelling(look: Look) -> bool {
    let code = matches!(look.role, Role::InlineCode | Role::CodeBlock);
    look.markup || look.folded || look.destination || code
}

/// The styles of `text` from byte `start` on, as part of the whole text.
pub(crate) fn style_from(text: &str, start: usize) -> SourceStyle {
    let runs = source_looks(text);
    let shown = runs.iter().filter(|(range, _)| range.end > start);
    let shown = shown.map(|(at, look)| (at.start.saturating_sub(start)..at.end - start, *look));
    let italic = text.len() > start && shown.clone().all(|(_, look)| look.role == Role::Italic);
    let skipped = shown.clone().filter(|(_, look)| skip_spelling(*look));
    let styles = shown.map(|(range, look)| (range, decoration(look).1));
    let styles = styles.filter(|(_, style)| *style != HighlightStyle::default());
    SourceStyle {
        skip_spelling: skipped.map(|(range, _)| range).collect(),
        prose: if italic {
            Type::ProseItalic
        } else {
            Type::Prose
        },
        decorations: styles
            .map(|(range, style)| TextDecoration::new(range, style))
            .collect(),
    }
}

gpui::actions!(
    markdown_source,
    [
        /// Ctrl+B
        ToggleStrong,
        /// Ctrl+I
        ToggleEmphasis,
        /// Ctrl+Shift+V
        PastePlain,
    ]
);

/// Only Markdown source acts on the first three.
pub(crate) fn bindings() -> [KeyBinding; 4] {
    [
        KeyBinding::new("ctrl-b", ToggleStrong, Some("Input")),
        KeyBinding::new("ctrl-shift-v", PastePlain, Some("Input")),
        KeyBinding::new("ctrl-i", ToggleEmphasis, Some("Input")),
        KeyBinding::new("ctrl-shift-z", library::Redo, Some("Input")),
    ]
}

#[cfg(test)]
#[test]
fn source_marks_markup_and_words() {
    let c = colors();
    let text = "# Rook\n\n## Tonight\n\nThe **bold** and *slanted* words, ***both***, `code`, ~~gone~~ and [[Hobb]].\n<!-- splat:check journey=j-1 at=12 sum=9f3a -->\n";
    let look = |(text, start): (&str, usize), words: &str| {
        let at = text.find(words).unwrap() - start;
        let styles = style_from(text, start).decorations.into_iter();
        let mut here = styles.filter(|style| style.range.contains(&at));
        here.next().map(|style| style.style).unwrap_or_default()
    };
    let color = |color| HighlightStyle {
        color: Some(color),
        ..HighlightStyle::default()
    };
    assert_eq!(look((text, 0), "Hobb"), color(c.accent));
    assert_eq!(look((text, 0), "journey"), color(c.faint));
    assert_eq!(look((text, 0), " words,"), HighlightStyle::default());
    for (words, faint, strong, italic) in [
        ("## ", true, false, false),
        ("**", true, true, false),
        ("bold", false, true, false),
        ("slanted", false, false, true),
        ("both", false, true, true),
    ] {
        let look = look((text, 0), words);
        assert_eq!(look.color == Some(c.faint), faint, "{words}");
        let weight = look.font_weight == Some(Type::ProseStrong.weight());
        assert!(weight || !strong, "{words}");
        assert_eq!(look.font_style.is_some(), italic, "{words}");
    }
    assert_eq!(look((text, 0), "code").background_color, Some(c.hover));
    assert!(look((text, 0), "gone").strikethrough.is_some());
    // Words after the start of their line keep the look of their block.
    assert!(look(("> - Quoted words", 4), "words").font_style.is_some());
}
