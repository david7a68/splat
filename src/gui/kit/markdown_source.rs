//! Markdown source styled where it is typed, for `TextEditor::markdown_source`. Only the look changes: every
//! character stays, markup included, so the file holds exactly what was typed.
//!
//! The looks come from the source parser (`markdown_source::source_looks`): strong words and minor
//! headings bold, italics and block quotes italic, inline code on its fill, struck words struck,
//! markup (`##`, `**`, a link's target, comments) faint, link words in the accent, and a rule under
//! each section heading.
//!
//! What GPUI's editor cannot do, and what it does in its place: one editor lays out one font size
//! and one family, so a title or section heading keeps the prose size and is bold, and code
//! keeps the prose face. A `splat:` mark stays in full, faint, as all markup is: folding it needs
//! an editor that can hide text, which gpui-component's cannot do safely (its inline tokens
//! change what the caret, the input method and extra carets step over).
use crate::gui::theme::{Type, colors};
use crate::markdown_view::LinkTarget;
use gpui::{HighlightStyle, StrikethroughStyle, px};
use gpui_component::input::{self as library, TextDecoration, TextareaState};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};
use splat_content_ui::markdown_source::{Role, source_looks};
use splat_content_ui::note_editor::history::Replacement;
use splat_content_ui::note_editor::markdown_keys::{MarkdownKey, markdown_key};
use std::ops::Range;

/// A source's decorations and the byte where each section heading ends.
pub(crate) struct SourceStyle {
    pub(crate) decorations: Vec<TextDecoration>,
    pub(crate) rules: Vec<usize>,
}

const OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_WIKILINKS);

/// Where each link that can be followed is in a text, markup included, and where it goes.
pub(crate) fn links(text: &str) -> Vec<(Range<usize>, LinkTarget)> {
    splat_content::markdown_events::offset_events(text, OPTIONS)
        .filter_map(|(event, range)| {
            let Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) = event
            else {
                return None;
            };
            let target = if matches!(link_type, LinkType::WikiLink { .. }) {
                // What the link names, read as the Reader reads it.
                let (_, _, note, _) = crate::world::each_link(&text[range.clone()]).pop()?;
                LinkTarget::Note(note)
            } else {
                LinkTarget::from_destination(&dest_url)?
            };
            Some((range, target))
        })
        .collect()
}

/// The link whose characters hold byte `at` of `text`.
pub(crate) fn link_at(text: &str, at: usize) -> Option<LinkTarget> {
    links(text)
        .into_iter()
        .find(|(range, _)| range.contains(&at))
        .map(|(_, target)| target)
}

/// The decorations of `text`: one for each stretch with a look of its own.
pub(crate) fn style(text: &str) -> SourceStyle {
    let c = colors();
    let (runs, rules) = source_looks(text);
    let decorations = runs
        .iter()
        .filter(|(range, _)| !range.is_empty())
        .filter_map(|(range, look)| {
            let face = match look.role {
                Role::Prose => None,
                Role::Strong | Role::MinorHeading => Some(Type::ProseStrong),
                Role::Italic => Some(Type::ProseItalic),
                Role::InlineCode | Role::CodeBlock => None,
                Role::Title => Some(Type::Title),
                Role::Section => Some(Type::Section),
            };
            let color = if look.markup || look.folded {
                Some(c.faint)
            } else if look.link {
                Some(c.accent)
            } else {
                None
            };
            let style = HighlightStyle {
                color,
                font_weight: face.map(|face| face.weight()),
                font_style: face
                    .filter(|face| *face == Type::ProseItalic)
                    .map(|face| face.style()),
                background_color: (look.role == Role::InlineCode && !look.markup)
                    .then_some(c.hover),
                strikethrough: (look.struck && !look.markup).then(|| StrikethroughStyle {
                    thickness: px(1.0),
                    color: Some(c.text),
                }),
                ..HighlightStyle::default()
            };
            (style != HighlightStyle::default()).then(|| TextDecoration::new(range.clone(), style))
        })
        .collect();
    SourceStyle { decorations, rules }
}

/// The decorations of `text` read after `lead` on its first line (an open list item's mark and
/// quote marks, which the seat does not hold): the styles `text` has in its place in the note,
/// with ranges and rules in `text`'s own bytes.
pub(crate) fn style_after(lead: &str, text: &str) -> SourceStyle {
    if lead.is_empty() {
        return style(text);
    }
    let shift = lead.len();
    let whole = style(&format!("{lead}{text}"));
    let decorations = whole
        .decorations
        .into_iter()
        .filter(|decoration| decoration.range.end > shift)
        .map(|decoration| {
            let range = decoration.range.start.max(shift) - shift..decoration.range.end - shift;
            TextDecoration::new(range, decoration.style)
        })
        .collect();
    let rules = whole
        .rules
        .into_iter()
        .filter(|rule| *rule >= shift)
        .map(|rule| rule - shift)
        .collect();
    SourceStyle { decorations, rules }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look_at(style: &SourceStyle, text: &str, words: &str) -> HighlightStyle {
        let at = text.find(words).expect("the words");
        style
            .decorations
            .iter()
            .find(|decoration| decoration.range.contains(&at))
            .map(|decoration| decoration.style)
            .unwrap_or_default()
    }

    #[test]
    fn source_marks_markup_words_and_section_rules() {
        let c = colors();
        let text = "# Rook\n\n## Tonight\n\nThe **bold** and *slanted* words, `code`, ~~gone~~ and [[Hobb]].\n";
        let style = style(text);
        assert_eq!(
            look_at(&style, text, "## ").color,
            Some(c.faint),
            "markup is faint"
        );
        assert_eq!(
            look_at(&style, text, "bold").font_weight,
            Some(Type::ProseStrong.weight()),
            "strong words are bold"
        );
        assert_eq!(look_at(&style, text, "**").color, Some(c.faint));
        assert_eq!(
            look_at(&style, text, "slanted").font_style,
            Some(Type::ProseItalic.style())
        );
        assert_eq!(
            look_at(&style, text, "code").background_color,
            Some(c.hover)
        );
        assert!(look_at(&style, text, "gone").strikethrough.is_some());
        assert_eq!(
            look_at(&style, text, "Hobb").color,
            Some(c.accent),
            "a link's words"
        );
        assert_eq!(look_at(&style, text, " words,"), HighlightStyle::default());
        // A `splat:` mark that Splat wrote shows raw, faint as markup is (no fold).
        let marked = "Road.\n<!-- splat:check journey=j-1 at=12 sum=9f3a -->\n";
        assert_eq!(
            look_at(&super::style(marked), marked, "journey").color,
            Some(c.faint)
        );
        // One rule, under `## Tonight` (a title has none, as in the Reader).
        assert_eq!(style.rules, vec![text.find("\n\nThe").unwrap()]);
        // Words read after the start of their line (an open quoted item's `> - `) keep the
        // quote's face, and a text that alone reads as a heading over a rule (`Raven\n- `)
        // has no rule after an item's mark.
        let quoted = "Quoted words";
        assert_eq!(
            look_at(&style_after("> - ", quoted), quoted, "words").font_style,
            Some(Type::ProseItalic.style()),
            "an item's words in a quote are italic"
        );
        assert!(style_after("- ", "Raven\n- ").rules.is_empty());
    }
}

gpui::actions!(
    markdown_source,
    [
        /// Ctrl+B in Markdown source (the session note, a template): strong marks around the
        /// words, or taken away (`markdown_keys`).
        ToggleStrong,
        /// Ctrl+I in Markdown source: emphasis marks around the words, or taken away.
        ToggleEmphasis,
        /// Ctrl+Shift+V in Markdown source: the clipboard's text goes in as it is, as typed
        /// words (a URL over selected words stays a URL).
        PastePlain,
    ]
);

/// The Markdown keys' bindings, in any text area; only Markdown source acts on them (the note
/// editor's key table, and `keys` here for a plain source field). And Ctrl+Shift+Z, Redo in any
/// text area, as Ctrl+Y is.
pub(crate) fn bindings() -> [gpui::KeyBinding; 4] {
    [
        gpui::KeyBinding::new("ctrl-b", ToggleStrong, Some("Input")),
        gpui::KeyBinding::new("ctrl-shift-v", PastePlain, Some("Input")),
        gpui::KeyBinding::new("ctrl-i", ToggleEmphasis, Some("Input")),
        gpui::KeyBinding::new("ctrl-shift-z", library::Redo, Some("Input")),
    ]
}

/// The Markdown keys in a plain source field (`TextEditor::markdown_source`): Enter, Ctrl+B,
/// Ctrl+I, Ctrl+] and Ctrl+[ go through the rules the note editor uses (`markdown_keys`), each
/// as one replace that the text area's own Undo takes back as one step. Shift+Enter, Ctrl+Enter,
/// and Enter where no rule applies act as before; Ctrl+B, Ctrl+I, Ctrl+] and Ctrl+[ do nothing
/// there. (Tab and Shift+Tab: `tab`.)
pub(crate) fn keys(frame: gpui::Div, input: &gpui::Entity<TextareaState>) -> gpui::Div {
    use gpui::InteractiveElement as _;
    let (enter, strong, emphasis) = (input.clone(), input.clone(), input.clone());
    let (plain, paste) = (input.clone(), input.clone());
    let (nest, unnest) = (input.clone(), input.clone());
    frame
        // Ctrl+] and Ctrl+[ are the list's keys only: where no rule applies (or the input method
        // composes) they do nothing, as in the note editor.
        .capture_action(move |_: &library::Indent, window, cx| {
            rewrite(&nest, Rule::Key(MarkdownKey::Nest), window, cx);
            cx.stop_propagation();
        })
        .capture_action(move |_: &library::Outdent, window, cx| {
            rewrite(&unnest, Rule::Key(MarkdownKey::Unnest), window, cx);
            cx.stop_propagation();
        })
        .capture_action(move |_: &library::Paste, window, cx| {
            let text = cx.read_from_clipboard().and_then(|item| item.text());
            if text.is_some_and(|text| rewrite(&paste, Rule::Link(&text), window, cx)) {
                cx.stop_propagation();
            }
        })
        .capture_action(move |_: &PastePlain, window, cx| {
            paste_plain(&plain, window, cx);
            cx.stop_propagation();
        })
        .capture_action(move |action: &library::Enter, window, cx| {
            if !action.secondary
                && !action.shift
                && rewrite(&enter, Rule::Key(MarkdownKey::Enter), window, cx)
            {
                cx.stop_propagation();
            }
        })
        .capture_action(move |_: &ToggleStrong, window, cx| {
            rewrite(&strong, Rule::Key(MarkdownKey::Strong), window, cx);
            cx.stop_propagation();
        })
        .capture_action(move |_: &ToggleEmphasis, window, cx| {
            rewrite(&emphasis, Rule::Key(MarkdownKey::Emphasis), window, cx);
            cx.stop_propagation();
        })
}

/// Tab (`back` false) or Shift+Tab in a plain source field: in a list item, the item goes one
/// level in or out (`MarkdownKey::Nest`), and where it cannot nothing happens; true then (the
/// key is taken). False elsewhere: the keyboard moves on. Marked text of the input method is
/// committed first, as the note editor ends a composition before Tab acts.
pub(crate) fn tab(
    input: &gpui::Entity<TextareaState>,
    back: bool,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) -> bool {
    use gpui::EntityInputHandler as _;
    input.update(cx, |input, cx| {
        if input.marked_text_range(window, cx).is_some() {
            input.unmark_text(window, cx);
        }
    });
    let key = if back {
        MarkdownKey::Unnest
    } else {
        MarkdownKey::Nest
    };
    // Outside a list item, one reading of the words; in one, Tab is the list's.
    let listed = {
        let input = input.read(cx);
        splat_content_ui::note_editor::markdown_keys::in_list_item(
            &input.value(),
            input.selected_range(),
        )
    };
    listed && {
        rewrite(input, Rule::Key(key), window, cx);
        true
    }
}

/// Ctrl+Shift+V: the clipboard's text into `input` as typed words, over the selection, with
/// `\n` line breaks. Nothing while the input method holds marked text or the field cannot be
/// edited.
pub(crate) fn paste_plain(
    input: &gpui::Entity<TextareaState>,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) {
    use gpui::EntityInputHandler as _;
    let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
        return;
    };
    let text = text.replace("\r\n", "\n");
    input.update(cx, |input, cx| {
        if input.is_editable() && input.marked_text_range(window, cx).is_none() {
            input.replace_text_in_range(None, &text, window, cx);
        }
    });
}

/// A rule that rewrites a plain source field's words: a Markdown key, or a URL pasted over
/// selected words (`markdown_keys::link_over`).
enum Rule<'a> {
    Key(MarkdownKey),
    Link(&'a str),
}

/// One Markdown key on a plain source field's text area: its rule's edit as one replace, then
/// the selection the rule leaves. False, and nothing changes, when the rule does not apply, the
/// field cannot be edited, or the input method holds marked text.
fn rewrite(
    input: &gpui::Entity<TextareaState>,
    key: Rule<'_>,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) -> bool {
    use gpui::EntityInputHandler as _;
    input.update(cx, |input, cx| {
        if !input.is_editable() || input.marked_text_range(window, cx).is_some() {
            return false;
        }
        let words = input.value();
        let (selection, reversed) = (input.selected_range(), input.is_selection_reversed());
        let edit = match key {
            Rule::Key(key) => {
                let Some(proposal) = markdown_key(key, &words, selection.clone(), reversed) else {
                    return false;
                };
                // The Reader decides whether the rule's edit is what it declares
                // (`kit::markdown::keys`).
                if !crate::gui::kit::markdown::KeyReader::of(cx)
                    .accepts(&words, &proposal, None, None)
                {
                    return false;
                }
                proposal.edit
            }
            Rule::Link(pasted) => {
                let Some(proposal) = splat_content_ui::note_editor::markdown_keys::link_over(
                    &words,
                    selection.clone(),
                    reversed,
                    pasted,
                ) else {
                    return false;
                };
                // The Reader draws the one link it proposes, or the paste goes in as text.
                if !crate::gui::kit::markdown::KeyReader::of(cx)
                    .accepts_link(&words, &proposal, None, None)
                {
                    return false;
                }
                proposal.edit
            }
        };
        let Replacement {
            range, text, after, ..
        } = edit;
        // Placing the selection where it is ends the text area's typing group: no typed letter
        // before or after joins the key's step.
        input.set_selected_range_with_direction(selection, reversed, cx);
        let units = |at: usize| words[..at].encode_utf16().count();
        input.replace_text_in_range(
            Some(units(range.start)..units(range.end)),
            &text,
            window,
            cx,
        );
        input.set_selected_range_with_direction(after.range(), after.reversed(), cx);
        true
    })
}
