//! Find or create a World note for this canvas. The session is only ever a
//! destination for Insert link, never the source of the card's text.
use crate::design::memo::{Revised, Revision};
use crate::design::outcome::{Messages, PaneFrame};
use crate::gui::kit::WithTooltip as _;
use crate::gui::pages::filters;
use crate::gui::pages::sessions::note::visible_editor;
use crate::gui::theme::{Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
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
    pub(super) place: Option<world::SuggestedPlace>,
    keys: kit::KeyList,
    matches: Option<Rc<Matches>>,
    shown: bool,
}

impl State {
    pub(super) fn words(&self) -> &str {
        &self.query
    }

    pub(super) fn resume(&mut self, words: String) {
        self.query.set(words);
        self.keys.reset();
        self.refocus();
    }

    pub(super) fn refocus(&mut self) {
        self.shown = false;
    }

    /// A name has done its job once the card is placed. A filter may
    /// still be useful for the next card on the same board.
    pub(super) fn placed(&mut self) {
        self.place = None;
        if !Query::parse(self.words()).filtered() {
            *self = Self::default();
        }
    }
}

struct Matches {
    index: std::sync::Arc<ContentIndex>,
    query: Revision,
    rows: crate::lookup::FileRows,
}

impl kit::RowIds for Matches {
    fn id(&self, row: usize) -> Option<gpui::SharedString> {
        self.rows.path(&self.index, row).map(Into::into)
    }

    fn row_of(&self, path: &str) -> Option<usize> {
        let at = self
            .index
            .campaign_file(self.index.campaign.as_ref()?.id, path)?;
        self.rows.position(&self.index, at)
    }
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
    let name = Query::parse(&state.query).text.to_lowercase();
    let changed = state
        .matches
        .as_ref()
        .is_none_or(|m| m.query != query || m.index.generation() != index.generation());
    if changed {
        state.matches = None;
    }
    let matches = state
        .matches
        .get_or_insert_with(|| {
            Rc::new(Matches {
                index: index.clone(),
                query,
                rows: index.world_files(&state.query),
            })
        })
        .clone();
    let words = state.query.as_str().to_owned();
    let pick = matches.clone();
    let paths = matches.clone();
    let source = index.clone();
    let keys = kit::Keys::new(
        matches.rows.len(),
        5,
        |root: &mut SplatRoot| &mut root.pages.canvas.actions.keys,
        move |root, row, _, cx| {
            if query != root.pages.canvas.actions.query.revision() {
                return;
            }
            let entry = &source.items[pick.rows.at(row)].entry;
            if let Some((campaign, now)) = super::super::world::world(root)
                && now.campaign == source.campaign
                && now.generation() == source.generation()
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
    let clear = matches.rows.unique(&index);
    if changed {
        // An arriving duplicate invalidates a default, but never overrides
        // a row the DM explicitly chose with the arrows.
        keys.suggest(root, clear.then_some(0), true);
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
    if matches.rows.is_empty() {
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
    let content = if !name.is_empty() && !clear {
        content.child(kit::secondary_text("Press Down to choose, then Enter."))
    } else {
        content
    };
    let rows = keys.clone();
    let list = keys.fill(
        "canvas-find-results",
        "World notes",
        root,
        cx.processor(move |root, range: std::ops::Range<usize>, _, cx| {
            let active = rows.active(root);
            range
                .map(|row| {
                    let item = &index.items[matches.rows.at(row)];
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
                    let label = item.matched_alias(&name).map_or_else(
                        || entry.name.clone(),
                        |alias| format!("{} · {alias}", entry.name),
                    );
                    let mut name = label.clone();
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
                        .child(kit::list::title(label, selected, &[]).flex_1().min_w_0())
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
    index: &std::sync::Arc<ContentIndex>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let title = creation_title(root)?;
    let query = root.pages.canvas.actions.query.revision();
    let path = world::new_entry_path(Some(index), title, &WorldType::NONE);
    let make = move |root: &mut SplatRoot,
                     kind: WorldType,
                     window: &mut Window,
                     cx: &mut Context<SplatRoot>| {
        if let Err(reason) = create(root, query, &kind, window, cx) {
            super::error(root, reason.clone());
            return kit::Answer::Refused(reason.into());
        }
        kit::Answer::Took
    };
    let plain = kit::Button::quiet("canvas-create-note", "Create note")
        .density(Density::Read)
        .blocked(world::entry_path_problem(index, &path))
        .on_click(cx.listener(move |root, _, window, cx| {
            make(root, WorldType::NONE, window, cx);
            cx.notify();
        }));
    let types = kit::world_type::menu_for(
        "canvas-types",
        kit::world_type::Action::Create {
            index,
            name: title,
            plain: false,
        },
        window,
        cx,
        make,
    );
    let place = super::super::world::reader::creation_place(
        "canvas-new-place",
        root.pages.canvas.actions.place.as_ref(),
        index,
        cx,
        move |root, place| {
            let state = &mut root.pages.canvas.actions;
            if state.query.revision() == query {
                state.place = place;
            }
        },
    );
    // Keep the type menu next to the search field. In a short Session
    // panel it needs the space below the button for all its choices.
    Some(
        kit::v_flex()
            .gap(XS)
            .child(
                kit::wrapping_row()
                    .gap_x(S)
                    .gap_y(XS)
                    .child(kit::button::flush_line([plain]))
                    .child(types),
            )
            .children(place)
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
    let made = world::create_placed(
        &campaign,
        Some(&index),
        root.pages.canvas.actions.place.as_ref(),
        name,
        kind,
        "",
    )?;
    root.app
        .lookup
        .files_written(crate::lookup::Changed::note(campaign.id, &made.relative));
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
