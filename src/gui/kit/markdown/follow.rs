//! Where a link goes when the DM follows it, and what it says about that.
use super::{LinkTarget, Markdown};
use crate::lookup::card::Destination;
use crate::markdown_view::{self, NOTE_LINK};
use crate::requests::LINK_INDEX;
use crate::rolls::{self, RollSource};
use gpui::{App, Window};

fn roll_source(doc: &Markdown) -> RollSource {
    if let Some((source, _)) = &doc.roll_source {
        return source.clone();
    }
    let stem = || {
        std::path::Path::new(doc.file.as_ref()?.path())
            .file_stem()?
            .to_str()
    };
    let name = doc.entry.as_ref().map(|name| name.as_ref());
    let name = name.or_else(stem).unwrap_or("Note");
    match &doc.file {
        Some(file) => RollSource::file(name, crate::lookup::Folder::Campaign, file.clone()),
        None => RollSource::text(name),
    }
}

pub(super) fn modes(doc: &Markdown, target: &LinkTarget) -> Option<rolls::Ask> {
    let LinkTarget::Roll(link @ splat::content::dice_text::RollLink::D20 { .. }) = target else {
        return None;
    };
    doc.on_target.is_none().then(|| rolls::Ask {
        intent: rolls::Intent::Number,
        roller: doc.roll_source.as_ref().and_then(|(_, row)| *row),
        ..rolls::Ask::action(None, &roll_source(doc), link.clone(), None)
    })
}

/// The host's handler takes a link first, then the app routes what the press leaves. `to` is
/// the place the link's card shows.
pub(super) fn follow(
    doc: &Markdown,
    target: &LinkTarget,
    to: Option<&Destination>,
    window: &mut Window,
    cx: &mut App,
) {
    crate::gui::kit::link_card::escape(window, cx);
    window.refresh();
    if let Some(on_target) = &doc.on_target {
        return on_target(target, window, cx);
    }
    let keys = window.modifiers();
    let ours = !doc.keeps_ctrl && !matches!(target, LinkTarget::Roll(_));
    if ours && crate::gui::kit::link::beside(to, keys, window, cx) {
        return;
    }
    match (target, &doc.on_note, &doc.on_own_note, &doc.on_named) {
        (LinkTarget::Note(words), Some(on_note), ..) => {
            let written = || Destination::from_note(None, words, doc.file.as_ref());
            return on_note(&to.cloned().unwrap_or_else(written), window, cx);
        }
        (LinkTarget::Note(words), None, Some(on_own_note), _) => {
            return on_own_note(words, window, cx);
        }
        (LinkTarget::Lookup(words), _, _, Some(on_named)) => return on_named(words, window, cx),
        _ => {}
    }
    if let Some(on_link) = &doc.on_link {
        match target {
            LinkTarget::Note(note) => return on_link(&format!("{NOTE_LINK}{note}"), window, cx),
            LinkTarget::Url(words) | LinkTarget::Lookup(words) => {
                return on_link(words, window, cx);
            }
            _ => {}
        }
    }
    if let LinkTarget::Url(url) = target {
        return cx.open_url(url);
    }
    let Some(ctx) = &doc.ctx else { return };
    match (target, to) {
        (LinkTarget::Relative(path), _) => {
            markdown_view::send_relative_link(ctx, path.clone(), doc.file.clone());
        }
        (LinkTarget::Note(_), Some(to))
        | (LinkTarget::Lookup(_), Some(to @ Destination::Object { .. })) => {
            markdown_view::send_destination(ctx, to.clone());
        }
        (LinkTarget::Note(note), None) => {
            markdown_view::send_note_link(ctx, note.clone(), doc.file.clone());
        }
        (LinkTarget::Lookup(words), _) => markdown_view::send_lookup_link(ctx, words.clone()),
        (LinkTarget::Roll(link), _) => {
            let mut ask = rolls::Ask {
                intent: rolls::Intent::Number,
                ..rolls::Ask::action(Some(ctx), &roll_source(doc), link.clone(), None)
            };
            let keys = window.modifiers();
            ask.hold(keys.shift, keys.control || keys.platform);
            ask.send(ctx);
        }
        (LinkTarget::Missing(_) | LinkTarget::Url(_), _) => {}
    }
}

pub(super) fn hint(target: &LinkTarget) -> Option<String> {
    match target {
        LinkTarget::Url(url) => Some(url.clone()),
        LinkTarget::Roll(link) => Some(rolls::hint(link)),
        LinkTarget::Missing(_) => Some("Create a note or choose an existing one".to_owned()),
        LinkTarget::Note(_) | LinkTarget::Relative(_) | LinkTarget::Lookup(_) => None,
    }
}

pub(super) fn destination(doc: &Markdown, target: &LinkTarget, cx: &App) -> Option<Destination> {
    if let Some(resolve) = &doc.destinations {
        return resolve(target, doc.file.as_ref(), cx);
    }
    let index = doc.ctx.as_ref()?.get(LINK_INDEX)?;
    match target {
        LinkTarget::Note(words) => Some(index.note_link(words, doc.file.as_ref())),
        LinkTarget::Lookup(words) => Some(index.bold_name(words)),
        _ => None,
    }
}

pub(super) fn accessible_name(doc: &Markdown, words: &str, target: &LinkTarget) -> String {
    let opens = |note: &str| {
        let index = doc.ctx.as_ref()?.get(LINK_INDEX)?;
        match index.resolve_link(note, doc.file.as_ref()) {
            crate::world::Go::Item(at, _) => Some(index.items[at].entry.name.clone()),
            _ => None,
        }
    };
    match target {
        LinkTarget::Missing(_) => format!("Repair link to {words}"),
        LinkTarget::Note(note) => match opens(note) {
            Some(name) if name != words => format!("{words} (opens {name})"),
            _ => words.to_owned(),
        },
        _ => words.to_owned(),
    }
}
