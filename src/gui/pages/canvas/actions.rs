//! Find or create a World note for this canvas. The session is only ever a
//! destination for Insert link, never the source of the card's text.
use crate::design::memo::Revised;
use crate::design::outcome::{Messages, PaneFrame};
use crate::gui::pages::filters;
use crate::gui::pages::sessions::note::visible_editor;
use crate::gui::theme::{Density, LIST_MEASURE, S};
use crate::gui::{SplatRoot, kit};
use crate::lookup::{ContentIndex, filters::Query};
use crate::world::{self, FooterAct, WorldType};
use gpui::{
    AnyElement, App, ClickEvent, Context, IntoElement, ParentElement, Pixels, Styled, Window, div,
};
use std::rc::Rc;

#[derive(Default)]
pub(super) struct State {
    query: Revised<String>,
    keys: kit::KeyList,
    paths: kit::KeptIndex,
    matches: Rc<Vec<usize>>,
    shown: bool,
}

/// World searches both names and prose. Put an exact title before a mention
/// of it, so Enter adds the named note even when many other notes refer to it.
fn find(index: &ContentIndex, query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return index
            .world_pages()
            .iter()
            .copied()
            .filter(|&at| index.items[at].is_campaign_file())
            .collect();
    }
    let mut rows = index
        .world_groups(&query)
        .into_values()
        .flatten()
        .map(|(at, _)| at)
        .filter(|&at| index.items[at].is_campaign_file())
        .collect::<Vec<_>>();
    let query = Query::parse(&query).text;
    rows.sort_by_cached_key(|&at| {
        let title = index.items[at].entry.name.to_lowercase();
        (
            title != query,
            !title.starts_with(&query),
            !title.contains(&query),
            at,
        )
    });
    rows
}

pub(super) fn render(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let cancel = kit::Button::quiet("canvas-find-cancel", "Cancel")
        .density(Density::Read)
        .on_click(kit::clicked(cx, super::cancel));
    let Some(index) = root.app.lookup.index().filter(|index| {
        index.campaign.as_ref().map(|campaign| campaign.id) == root.app.campaigns.active_id()
    }) else {
        return kit::v_flex()
            .child(kit::secondary_text("Loading notes…"))
            .child(kit::button::flush_line([cancel]))
            .into_any_element();
    };
    let state = &mut root.pages.canvas.actions;
    let query = state.query.revision();
    let focus = !state.shown;
    state.shown = true;
    let (paths, _) = state.paths.made((index.generation(), query), || {
        let rows = find(&index, &state.query);
        let paths = rows
            .iter()
            .map(|&at| Some(index.items[at].entry.path.clone().into()))
            .collect();
        state.matches = Rc::new(rows);
        paths
    });
    let words = state.query.as_str().to_owned();
    let matches = state.matches.clone();
    let pick = matches.clone();
    let source = index.clone();
    let keys = kit::Keys::new(
        matches.len(),
        8,
        |root: &mut SplatRoot| &mut root.pages.canvas.actions.keys,
        move |root, row, _, cx| {
            if query != root.pages.canvas.actions.query.revision() {
                return;
            }
            let entry = &source.items[pick[row]].entry;
            let found = root.app.lookup.index().is_some_and(|now| {
                now.campaign == source.campaign
                    && root
                        .app
                        .campaigns
                        .active_id()
                        .and_then(|campaign| now.campaign_file(campaign, &entry.path))
                        .is_some_and(|at| {
                            let item = &now.items[at];
                            item.entry.id == entry.id && world::is_world(item)
                        })
            });
            if found {
                super::place(
                    root,
                    &entry.path,
                    (entry.kind == "world").then_some(entry.id),
                    false,
                );
            } else {
                super::error(root, "The note changed. Choose it again.".into());
            }
            cx.notify();
        },
    )
    .indexed(move |_| paths.clone());
    if !matches.is_empty() && keys.active(root).is_none() {
        keys.set_active(root, 0);
    }
    let close = cx.weak_entity();
    let field = kit::TextField::search_for(
        "canvas-find",
        words.clone(),
        "Find a World note",
        "Find a World note…",
        cx,
        |root: &mut SplatRoot, words| {
            let search = &mut root.pages.canvas.actions;
            search.query.set(words.to_owned());
            search.keys.reset();
        },
    )
    .focus(focus)
    .on_escape(move |_, cx| {
        let _ = close.update(cx, |root, cx| {
            super::cancel(root);
            cx.notify();
        });
    });
    let mut buttons = vec![cancel];
    if creation_title(root).is_some() {
        for (label, kind) in [
            ("Create note", WorldType::NONE),
            ("Create storyline", WorldType::STORYLINE),
        ] {
            buttons.push(
                kit::Button::quiet(label, label)
                    .density(Density::Read)
                    .blocked(words.trim().is_empty().then_some("Type a title first."))
                    .on_click(kit::clicked(cx, move |root| {
                        if root.pages.canvas.actions.query.revision() == query {
                            create(root, &kind);
                        }
                    })),
            );
        }
    }
    let content = kit::v_flex()
        .flex_1()
        .max_w(LIST_MEASURE)
        .min_h_0()
        .gap(S)
        .child(filters::search(
            filters::Host::Canvas,
            field,
            Some(&keys),
            width.min(LIST_MEASURE),
            window,
            cx,
        ))
        .child(kit::button::flush_line(buttons));
    if matches.is_empty() {
        return content
            .child(kit::secondary_text(filters::empty(
                &words,
                Some(&index),
                "notes",
            )))
            .into_any_element();
    }
    let rows = keys.clone();
    let list = keys.fill(
        "canvas-find-results",
        "World notes",
        root,
        cx.processor(move |root, range: std::ops::Range<usize>, _, cx| {
            let active = rows.active(root);
            range
                .map(|row| {
                    let entry = &index.items[matches[row]].entry;
                    kit::two_line_row(
                        ("canvas-found", row),
                        entry.name.clone(),
                        entry.path.clone(),
                        active == Some(row),
                    )
                    .bind(&rows, row, cx.weak_entity())
                })
                .collect::<Vec<_>>()
        }),
        cx,
    );
    content
        .child(div().flex_1().min_h_0().child(list))
        .into_any_element()
}

/// A structured query is only a search. Even a partial operator must
/// disappear from the field before creation can use its words as a title.
fn creation_title(root: &SplatRoot) -> Option<&str> {
    let state = &root.pages.canvas;
    let super::Mode::Search { replace: None } = state.mode else {
        return None;
    };
    let title = state.actions.query.trim();
    (!Query::parse(title).filtered()).then_some(title)
}

fn create(root: &mut SplatRoot, kind: &WorldType) {
    let (Some(campaign), Some(index)) = (
        root.app.campaigns.active_campaign(),
        root.app.lookup.index(),
    ) else {
        return;
    };
    let Some(name) = creation_title(root) else {
        return;
    };
    if index.campaign.as_ref() != Some(&campaign) {
        return;
    }
    match world::create_placed(&campaign, Some(&index), None, name, kind, "") {
        Ok(made) => {
            let path = made.relative.clone();
            let id = root.app.world_page.creations.record(&campaign, made, None);
            root.app.lookup.refresh();
            root.app.lookup.files_changed = true;
            super::place(root, &path, (!kind.is_none()).then_some(id), true);
        }
        Err(reason) => super::error(root, reason),
    }
}

/// The same creation receipt as World and Lookup. Removing a placement
/// only affects the canvas. Undo create checks for edits and incoming links.
pub(super) fn creation(
    root: &mut SplatRoot,
    id: &str,
    scope: &kit::UndoScope,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let (Some(index), Some(at)) = (root.app.lookup.index(), super::resolved(root, id)) else {
        return Vec::new();
    };
    let frame = PaneFrame::new();
    let mut messages = Messages::new();
    root.app.world_page.creations.messages(
        &frame,
        &mut messages,
        &index.items[at],
        &index,
        &root.app.lookup.reader,
    );
    kit::messages::lines(
        "canvas-creation",
        scope,
        messages.into_plain(),
        kit::messages::handler(cx, |root, press, _, cx| {
            if let FooterAct::UndoCreation(id) = press.id {
                root.undo_creation(id, press.ticket, cx);
            }
        }),
    )
}

fn key(root: &SplatRoot, id: &str) -> Option<kit::NoteKey> {
    let index = root.app.lookup.index()?;
    let entry = &index.items[super::resolved(root, id)?].entry;
    Some(kit::NoteKey::File {
        id: entry.id,
        path: entry.path.clone().into(),
    })
}

/// Bind both ends of the action to what the DM saw. Release the root before
/// calling the editor, whose edit callback borrows that same root.
pub(super) fn insert_link(
    root: &SplatRoot,
    id: &str,
    cx: &Context<SplatRoot>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let host = cx.weak_entity();
    let card = id.to_owned();
    let target = key(root, id);
    let session = root.app.sessions.gv_selected();
    let revision = root.app.sessions.gv_note_snapshot().map(|s| s.revision);
    move |_, window, cx| {
        let Some(host) = host.upgrade() else { return };
        let root = host.read(cx);
        let editor = visible_editor(root).filter(|editor| {
            super::beside_draft(root)
                && root.app.sessions.gv_selected() == session
                && revision.is_some()
                && editor.read(cx).revision == revision
                && root.app.sessions.gv_note_snapshot().map(|s| s.revision) == revision
                && key(root, &card) == target
        });
        let result = match (editor, &target) {
            (Some(editor), Some(target)) => editor
                .insert_link(target, window, cx)
                .map(|()| editor.focus(window, cx)),
            _ => Err("The note or session changed. Choose the link again.".into()),
        };
        host.update(cx, |root, cx| {
            root.pages.canvas.error = result.err();
            cx.notify();
        });
    }
}
