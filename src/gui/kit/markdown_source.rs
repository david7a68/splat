//! Markdown source styled where it is typed, and its keys in a plain source field.
use super::markdown::{KeyReader, link_index_of, relative_note};
use crate::gui::theme::{Type, TypeFace, colors};
use crate::lookup::{MISSING_LINK, NoteFile};
use crate::markdown_view::LinkTarget;
use gpui::{
    App, Div, Entity, EntityInputHandler as _, HighlightStyle, InteractiveElement as _, KeyBinding,
    StrikethroughStyle, Window, px,
};
use gpui_component::input::{self as library, TextDecoration, TextareaState};
use pulldown_cmark::{Event, LinkType, Tag};
use splat_content::content::source_events;
use splat_content_ui::markdown_source::{Look, Role, source_looks};
use splat_content_ui::note_editor::history::Replacement;
use splat_content_ui::note_editor::markdown_keys::{self, MarkdownKey, markdown_key};
use std::ops::Range;

pub(crate) struct SourceStyle {
    pub(crate) skip_spelling: Vec<Range<usize>>,
    /// The base face for text outside a code run.
    pub(crate) prose: Type,
    pub(crate) decorations: Vec<TextDecoration>,
    /// Where each section heading ends.
    pub(crate) rules: Vec<usize>,
}

/// The links as written: a relative path is resolved at the press.
fn links(text: &str) -> impl Iterator<Item = (Range<usize>, LinkTarget)> {
    source_events(text).filter_map(move |(event, range)| {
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
        Role::Strong | Role::StrongItalic | Role::MinorHeading => Some(Type::ProseStrong),
        Role::Italic => Some(Type::ProseItalic),
        Role::InlineCode | Role::CodeBlock => Some(Type::Mono),
        Role::Title => Some(Type::Title),
        Role::Section => Some(Type::Section),
    };
    let faint = look.markup || look.folded;
    let italic = matches!(look.role, Role::Italic | Role::StrongItalic);
    let style = HighlightStyle {
        color: faint.then_some(c.faint).or(look.link.then_some(c.accent)),
        font_family: (face == Some(Type::Mono)).then(|| Type::Mono.family_name()),
        font_weight: face.map(|face| face.weight()),
        font_style: italic.then(|| Type::ProseItalic.style()),
        background_color: (look.role == Role::InlineCode && !look.markup).then_some(c.hover),
        strikethrough: (look.struck && !look.markup).then(|| StrikethroughStyle {
            thickness: px(1.0),
            color: Some(c.text),
        }),
        ..HighlightStyle::default()
    };
    (face, style)
}

pub(super) fn skip_spelling(look: Look) -> bool {
    let code = matches!(look.role, Role::InlineCode | Role::CodeBlock);
    look.markup || look.folded || look.destination || code
}

pub(crate) fn style(text: &str) -> SourceStyle {
    style_from(text, 0)
}

/// The styles of `text` from byte `start` on, as part of the whole text.
pub(crate) fn style_from(text: &str, start: usize) -> SourceStyle {
    let (runs, rules) = source_looks(text);
    let shown = runs.iter().filter(|(range, _)| range.end > start);
    let shown = shown.map(|(at, look)| (at.start.saturating_sub(start)..at.end - start, *look));
    let italic = text.len() > start && shown.clone().all(|(_, look)| look.role == Role::Italic);
    let skipped = shown.clone().filter(|(_, look)| skip_spelling(*look));
    let styles = shown.map(|(range, look)| (range, decoration(look).1));
    let styles = styles.filter(|(_, style)| *style != HighlightStyle::default());
    let rules = rules.into_iter();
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
        rules: rules.filter_map(|rule| rule.checked_sub(start)).collect(),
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

/// Gives a plain source field the Markdown keys of the note editor.
pub(crate) fn keys(frame: Div, input: &Entity<TextareaState>) -> Div {
    fn on<A: gpui::Action>(frame: Div, input: &Entity<TextareaState>, key: MarkdownKey) -> Div {
        let input = input.clone();
        frame.capture_action(move |_: &A, window, cx| {
            press(&input, key, window, cx);
            cx.stop_propagation();
        })
    }
    let frame = on::<library::Indent>(frame, input, MarkdownKey::Nest);
    let frame = on::<library::Outdent>(frame, input, MarkdownKey::Unnest);
    let frame = on::<ToggleStrong>(frame, input, MarkdownKey::Strong);
    let frame = on::<ToggleEmphasis>(frame, input, MarkdownKey::Emphasis);
    let (enter, paste, plain) = (input.clone(), input.clone(), input.clone());
    frame
        .capture_action(move |action: &library::Enter, window, cx| {
            let plain = !action.secondary && !action.shift;
            if plain && press(&enter, MarkdownKey::Enter, window, cx) {
                cx.stop_propagation();
            }
        })
        .capture_action(move |_: &library::Paste, window, cx| {
            let clipboard = cx.read_from_clipboard();
            let text = clipboard.as_ref().and_then(|item| item.text());
            let words = || super::rich_paste::markdown(clipboard.as_ref());
            if text.is_some_and(|text| paste_link(&paste, &text, window, cx))
                || words().is_some_and(|words| paste_plain(&paste, &words, window, cx))
            {
                cx.stop_propagation();
            }
        })
        .capture_action(move |_: &PastePlain, window, cx| {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                paste_plain(&plain, &text, window, cx);
            }
            cx.stop_propagation();
        })
}

/// Tab moves a list item a level in, or out with `back`. False where there is no list.
pub(crate) fn tab(
    input: &Entity<TextareaState>,
    back: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let listed = input.update(cx, |input, cx| {
        if input.marked_text_range(window, cx).is_some() {
            input.unmark_text(window, cx);
        }
        markdown_keys::in_list_item(&input.value(), input.selected_range())
    });
    let key = if back {
        MarkdownKey::Unnest
    } else {
        MarkdownKey::Nest
    };
    if listed {
        press(input, key, window, cx);
    }
    listed
}

/// Put `text` over the selection as it is. False where the input takes no edit.
pub(crate) fn paste_plain(
    input: &Entity<TextareaState>,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let text = text.replace("\r\n", "\n");
    input.update(cx, |input, cx| {
        let free = input.is_editable() && input.marked_text_range(window, cx).is_none();
        if free {
            input.replace(text, window, cx);
        }
        free
    })
}

fn press(
    input: &Entity<TextareaState>,
    key: MarkdownKey,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let edit = |words: &str, at, reversed, cx: &mut App| {
        let proposal = markdown_key(key, words, at, reversed)?;
        let accepted = KeyReader::of(cx).accepts(words, &proposal, None, None);
        accepted.then_some(proposal.edit)
    };
    rewrite(input, edit, window, cx)
}

/// A web address pasted over words makes them a link.
fn paste_link(
    input: &Entity<TextareaState>,
    pasted: &str,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let edit = |words: &str, at, reversed, cx: &mut App| {
        let proposal = markdown_keys::link_over(words, at, reversed, pasted)?;
        let accepted = KeyReader::of(cx).accepts_link(words, &proposal, None, None);
        accepted.then_some(proposal.edit)
    };
    rewrite(input, edit, window, cx)
}

/// One edit, as its own Undo step. False when there is none.
fn rewrite(
    input: &Entity<TextareaState>,
    edit: impl FnOnce(&str, Range<usize>, bool, &mut App) -> Option<Replacement>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    input.update(cx, |input, cx| {
        if !input.is_editable() || input.marked_text_range(window, cx).is_some() {
            return false;
        }
        let words = input.value();
        let (selection, reversed) = (input.selected_range(), input.is_selection_reversed());
        let Some(edit) = edit(&words, selection.clone(), reversed, cx) else {
            return false;
        };
        // It ends the typing group of the text area's Undo.
        input.set_selected_range_with_direction(selection, reversed, cx);
        let units = |at: usize| words[..at].encode_utf16().count();
        let range = units(edit.range.start)..units(edit.range.end);
        input.replace_text_in_range(Some(range), &edit.text, window, cx);
        input.set_selected_range_with_direction(edit.after.range(), edit.after.reversed(), cx);
        true
    })
}

#[cfg(test)]
#[test]
fn source_marks_markup_words_and_section_rules() {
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
    assert_eq!(style(text).rules, [text.find("\n\nThe").unwrap()]);
    // Words after the start of their line keep the look of their block.
    assert!(look(("> - Quoted words", 4), "words").font_style.is_some());
    assert!(style_from("- Raven\n- ", 2).rules.is_empty());
}
