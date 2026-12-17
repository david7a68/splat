//! Find or create a World note for this canvas. The session is only ever a
//! destination for Insert link, never the source of the card's text.
use crate::design::memo::{Revised, Revision};
use crate::design::outcome::{Messages, PaneFrame};
use crate::gui::kit::WithTooltip as _;
use crate::gui::pages::filters;
use crate::gui::pages::sessions::note::visible_editor;
use crate::gui::theme::{Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::lookup::{ContentIndex, filters::Query};
use crate::world::{self, FooterAct, WorldType};
use gpui::{
    AnyElement, App, ClickEvent, Context, InteractiveElement, IntoElement, ParentElement, Pixels,
    Styled, Window, div,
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
    let Some(index) = root.app.lookup.index().filter(|index| {
        index.campaign.as_ref().map(|campaign| campaign.id) == root.app.campaigns.active_id()
    }) else {
        return kit::secondary_text("Loading notes…").into_any_element();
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
        5,
        |root: &mut SplatRoot| &mut root.pages.canvas.actions.keys,
        move |root, row, _, cx| {
            if query != root.pages.canvas.actions.query.revision() {
                return;
            }
            let entry = &source.items[pick[row]].entry;
            if let Some((campaign, now)) = super::super::world::world(root)
                && now.campaign == source.campaign
                && let Some(at) = now.campaign_file(campaign.id, &entry.path)
                && now.items[at].entry.id == entry.id
                && world::is_world(&now.items[at])
            {
                let item = &now.items[at];
                // Sync copies use temporary lookup IDs until the DM repairs them.
                if now.duplicate_copies(item).is_some() {
                    super::error(
                        root,
                        format!(
                            "{} shares an ID with another file. Repair the copies in World first.",
                            entry.path
                        ),
                    );
                } else {
                    super::place(root, super::Source::Existing(item));
                }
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
    let adding = matches!(
        root.pages.canvas.mode,
        super::Mode::Search {
            placement: super::Placement::Add(_),
            ..
        }
    );
    let prompt = if adding {
        "Find or create a note"
    } else {
        "Find a World note"
    };
    let field = kit::TextField::search_for(
        "canvas-find",
        words.clone(),
        prompt,
        format!("{prompt}…"),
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
    let actions = creation_actions(root, &index, window, cx);
    let can_create = actions.is_some();
    let content = kit::v_flex()
        .size_full()
        .gap(S)
        .child(filters::search(
            filters::Host::Canvas,
            field,
            Some(&keys),
            width,
            window,
            cx,
        ))
        .children(actions);
    if matches.is_empty() {
        if words.trim().is_empty() {
            return content
                .child(kit::secondary_text(if adding {
                    "Type a name to create your first note."
                } else {
                    "No World notes to reconnect. Restore the note or create one first."
                }))
                .into_any_element();
        }
        if can_create {
            return content
                .child(kit::secondary_text("No matches. Create a note above."))
                .into_any_element();
        }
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
                    let item = &index.items[matches[row]];
                    let entry = &item.entry;
                    let placed = matches!(
                        root.pages.canvas.mode,
                        super::Mode::Search {
                            placement: super::Placement::Add(_),
                            ..
                        }
                    ) && super::board(root)
                        .is_some_and(|board| board.placement(&entry.path, entry.id).is_some());
                    let kind = super::note::type_name(item);
                    let mut name = entry.name.clone();
                    let mut detail = kit::h_flex().gap(XS).min_w_0();
                    if let Some(kind) = kind {
                        name.push_str(&format!(" · {kind}"));
                        detail = detail.child(
                            kit::secondary_text(format!("{kind} ·"))
                                .max_w(gpui::relative(0.5))
                                .truncate()
                                .flex_none(),
                        );
                    }
                    name.push_str(&format!(" · {}", entry.path));
                    if placed {
                        name.push_str(" · On canvas");
                    }
                    let path =
                        kit::text::path_line(Type::Small, colors().muted, entry.path.clone())
                            .min_w_0()
                            .id(("canvas-found-path", row))
                            .with_tooltip(entry.path.clone());
                    let selected = active == Some(row);
                    let title = kit::h_flex()
                        .min_w_0()
                        .gap(XS)
                        .child(
                            kit::list::title(entry.name.clone(), selected, &[])
                                .flex_1()
                                .min_w_0(),
                        )
                        .children(placed.then(|| kit::secondary_text("On canvas").flex_none()));
                    kit::Row::new(("canvas-found", row), name)
                        .height(Density::Glance.row() + S)
                        .selected(selected)
                        .child(kit::list::two_lines(title, detail.child(path)))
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

fn creation_actions(
    root: &SplatRoot,
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let title = creation_title(root)?;
    let query = root.pages.canvas.actions.query.revision();
    let conflict = |kind: &WorldType| {
        let path = world::new_entry_path(Some(index), title, kind);
        world::entry_path_problem(index, &path)
    };
    let make = |kind| {
        cx.listener(move |root, _, window, cx| {
            if let Err(reason) = create(root, query, &kind, window, cx) {
                super::error(root, reason);
            }
            cx.notify();
        })
    };
    let plain = kit::Button::quiet("canvas-create-note", "Create note")
        .density(Density::Read)
        .blocked(conflict(&WorldType::NONE))
        .on_click(make(WorldType::NONE));
    const OTHER: &str = "canvas-custom-type";
    let types = if kit::menu::is_open(&OTHER.into(), window, cx) {
        let source = kit::picker::Indexed::new(|root: &SplatRoot| root.app.lookup.custom_types());
        kit::Picker::new(OTHER, "Create by type", source, cx)
            .chosen("Another type", None)
            .search_name("Find or enter a type")
            .width(gpui::px(136.))
            .create("Use")
            .on_pick(move |root, pick, window, cx| {
                let kind = match pick {
                    kit::Pick::Row(kind) => kind,
                    kit::Pick::Create(words) => WorldType::from_words(&words),
                    kit::Pick::Clear => return kit::Answer::Took,
                };
                match create(root, query, &kind, window, cx) {
                    Ok(()) => kit::Answer::Took,
                    Err(reason) => kit::Answer::Refused(reason.into()),
                }
            })
            .into_any_element()
    } else {
        let mut types = kit::MenuButton::new(
            "canvas-types",
            kit::Button::quiet("canvas-create-type", "Create by type")
                .density(Density::Read)
                .icon_after(icons::DOWN),
        );
        for entry in world::BUILTINS {
            types = types.item(
                kit::MenuItem::new(world::type_label(&entry.kind()))
                    .accessible_name(entry.command)
                    .detail(entry.description)
                    .blocked(conflict(&entry.kind()))
                    .on_click(make(entry.kind())),
            );
        }
        types
            .item(
                kit::MenuItem::new("Another type…")
                    .rule_before()
                    .detail("Find or enter a type")
                    .on_click(|_, window, cx| kit::picker::open(OTHER, window, cx)),
            )
            .into_any_element()
    };
    Some(
        kit::wrapping_row()
            .gap_x(S)
            .gap_y(XS)
            .child(kit::button::flush_line([plain]))
            .child(types)
            .into_any_element(),
    )
}

/// A structured query is only a search. Even a partial operator must
/// disappear from the field before creation can use its words as a title.
fn creation_title(root: &SplatRoot) -> Option<&str> {
    let state = &root.pages.canvas;
    let super::Mode::Search {
        placement: super::Placement::Add(_),
        ..
    } = state.mode
    else {
        return None;
    };
    let title = state.actions.query.trim();
    (!title.is_empty() && !Query::parse(title).filtered()).then_some(title)
}

fn create(
    root: &mut SplatRoot,
    query: Revision,
    kind: &WorldType,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Result<(), String> {
    let Some((campaign, index)) = super::super::world::world(root) else {
        return Ok(());
    };
    let Some(name) = creation_title(root) else {
        return Ok(());
    };
    if index.campaign.as_ref() != Some(&campaign)
        || root.pages.canvas.actions.query.revision() != query
    {
        return Ok(());
    }
    let made = world::create_placed(&campaign, Some(&index), None, name, kind, "")?;
    root.app.lookup.refresh();
    root.app.lookup.files_changed = true;
    window.focus(&root.focus, cx);
    let placement = super::place(
        root,
        super::Source::Created(&made.relative, (!kind.is_none()).then_some(made.id)),
    );
    root.app.world_page.creations.record(
        &campaign,
        made,
        placement.map(world::creation::SavedCard::Canvas),
    );
    Ok(())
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
