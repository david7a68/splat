//! `/` in the note (`sessions/slash.rs`): a short menu of commands at the note. `Search` links an
//! entry or a note; `Generate NPC` rolls one from the campaign's tables, saves it to the World,
//! and links it. The link goes where the `/` was typed, so the DM keeps writing. Up, Down and
//! Enter choose; Escape closes and leaves the words as they are. With only the `/` typed, Enter
//! still ends the line. The menu has these keys only while the note or the menu has the
//! keyboard, and a press outside the menu closes it. Each view of the note (`NoteView`: the
//! page, the Notes panel, a DM screen section tile on this session's note) has the menu, at its
//! own editor.
use super::NoteView;
use super::note;
use crate::gui::{SplatRoot, kit, theme};
use crate::sessions::page::gpui_facade::slash as rules;
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};
use splat_content_ui::note_editor::history::{Place, Snapshot};
use splat_content_ui::note_editor::slice;
use std::ops::Range;
use theme::{L, M, S, Type, XS, colors};
use uuid::Uuid;

/// The menu's width (`MENU_WIDTH`).
const MENU_WIDTH: gpui::Pixels = px(320.0);

/// An open `/` menu: whose note, the view it was opened in, its place in the note, and its stage. The place is a kept
/// range of the draft's words (`Place`, bytes of the whole note): the `/` and the command's
/// letters while the menu lists commands, the place the result goes after. It reads back only
/// while the draft's words are the revision it was kept at, and it is read against the draft
/// right before any word changes or anything is saved; any other change (a program write, a
/// reload, another session) closes the menu, and changes no word.
pub(super) struct Open {
    session: Option<Uuid>,
    view: NoteView,
    /// The editor it was opened in: a tile's is stamped with its note and its heading
    /// (`screen::session_editor`), so another heading, another session or a tile that is gone
    /// names another editor, or none.
    owner: kit::NoteHandle,
    place: Place,
    stage: Stage,
}

/// The note's `/` menu, while one is open. It is read only through [`owned`]: the menu of the
/// editor that shows it now. Once that editor is not shown, or shows another note or heading, the
/// menu reads as closed: it takes no key, draws nothing and writes nothing.
#[derive(Default)]
pub(super) struct Menu(Option<Open>);

impl Menu {
    pub(super) fn close(&mut self) {
        self.0 = None;
    }

    /// DM screen tiles left the screen (`screen::tiles_hidden`): a menu opened in one of them
    /// (`left`) ends there, so it does not show again when the tile does. A menu of another view
    /// stays.
    pub(super) fn tiles_hidden(&mut self, left: &dyn Fn(&crate::screen::TabKey) -> bool) {
        if matches!(
            &self.0,
            Some(Open {
                view: NoteView::Tile(key),
                ..
            }) if left(key)
        ) {
            self.0 = None;
        }
    }

    /// Whether no menu is kept, shown or not (tests).
    #[cfg(test)]
    pub(super) fn is_closed(&self) -> bool {
        self.0.is_none()
    }
}

/// The open menu, while its owner shows it: the session's note it was opened on, in the editor
/// it was opened in. The one read of the menu.
fn owned(root: &SplatRoot) -> Option<&Open> {
    let open = root.pages.sessions.note.slash.0.as_ref()?;
    (open.session == root.app.sessions.gv_selected()
        && note::handle(root, &open.view).as_ref() == Some(&open.owner))
    .then_some(open)
}

/// The open menu, as [`owned`] reads it, to change its stage or its place.
fn owned_mut(root: &mut SplatRoot) -> Option<&mut Open> {
    owned(root)?;
    root.pages.sessions.note.slash.0.as_mut()
}

enum Stage {
    Menu {
        highlight: usize,
        /// Up or Down moved the highlight: Enter chooses, also with no letters typed.
        moved: bool,
    },
    Search {
        query: String,
        highlight: usize,
        focus: bool,
    },
    Npc {
        npc: Option<splat_content_ui::npc_generator::Generated>,
        error: Option<String>,
        /// The menu's `Undo reroll all`; the menu's close drops it with the stage.
        rerolled: splat_content_ui::npc_generator::RerollUndo,
    },
}

fn chars_before(words: &str, byte: usize) -> usize {
    splat_content_ui::note_editor::slice(words, 0..byte)
        .chars()
        .count()
}

/// The DM's edit of the note, which the draft took (`now` is the draft after it): open the menu
/// on a new `/` at a word's start; follow the letters typed after it while the menu lists
/// commands. Positions are bytes of the whole note, kept against the draft.
pub(super) fn follow(
    root: &mut SplatRoot,
    view: &NoteView,
    typed: Option<&str>,
    caret: usize,
    now: &Snapshot,
) {
    let session = root.app.sessions.gv_selected();
    let words: &str = &now.words;
    let keep = |root: &SplatRoot, range: Range<usize>| {
        root.app.sessions.gv_note_place(now.revision, range)
    };
    match owned(root).filter(|open| open.view == *view) {
        Some(open) => {
            if let Stage::Menu { .. } = open.stage {
                // The DM's own typing moves the words on purpose: the place is kept again from
                // the draft now, the `/` before the caret and the letters after it.
                let slash = slice(words, 0..caret).rfind('/');
                let typed = slash.map(|at| &words[at + 1..caret]);
                let found = typed.and_then(rules::commands);
                let place = slash.and_then(|at| keep(root, at..caret));
                let kept = if let (
                    Some(found),
                    Some(place),
                    Some(Open {
                        stage: Stage::Menu { highlight, .. },
                        place: kept,
                        ..
                    }),
                ) = (found, place, owned_mut(root))
                {
                    *highlight = (*highlight).min(found.len() - 1);
                    *kept = place;
                    true
                } else {
                    false
                };
                if !kept {
                    root.pages.sessions.note.slash.close();
                }
            }
        }
        None => {
            root.pages.sessions.note.slash.close();
            let typed_one = typed.is_some_and(|typed| typed.chars().count() == 1);
            // The editor the DM typed in: the menu's owner. A view with no editor drawn opens
            // none.
            let owner = note::handle(root, view);
            if typed_one
                && rules::opens_at(words, chars_before(words, caret))
                && let Some(owner) = owner
            {
                let at = slice(words, 0..caret)
                    .char_indices()
                    .next_back()
                    .map_or(0, |(at, _)| at);
                if let Some(place) = keep(root, at..caret) {
                    root.pages.sessions.note.slash.0 = Some(Open {
                        session,
                        view: view.clone(),
                        owner,
                        place,
                        stage: Stage::Menu {
                            highlight: 0,
                            moved: false,
                        },
                    });
                }
            }
        }
    }
}

/// The open menu's place now (bytes of the whole note), with the draft's words; `None` when the
/// words changed since it was kept, or when the place is not in its owner's window now (a tile
/// shows only its section): then the menu closes. Every write of the menu takes its place here.
fn place(root: &SplatRoot, cx: &gpui::App) -> Option<(Range<usize>, Snapshot)> {
    let open = owned(root)?;
    let (range, now) = root.app.sessions.gv_note_place_read(&open.place)?;
    let window = open.owner.window(cx);
    (window.start <= range.start && range.end <= window.end).then_some((range, now))
}

/// Up, Down, Enter and Escape reach the open menu before any key binding (the editor's own,
/// the root's Escape): a keystroke interceptor, kept for the root's life. A key the menu does not
/// take goes to the note's other keys (`note::keys`).
pub(super) fn init(window: &mut Window, cx: &mut Context<SplatRoot>) -> gpui::Subscription {
    let _ = window;
    let root = cx.entity().downgrade();
    cx.intercept_keystrokes(move |event, window, cx| {
        let _ = root.update(cx, |root, cx| {
            if !keys(root, &event.keystroke, window, cx) {
                note::keys(root, &event.keystroke, window, cx);
            }
        });
    })
}

/// The open menu's keys; true when it took the key.
fn keys(
    root: &mut SplatRoot,
    keystroke: &gpui::Keystroke,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let Some(open) = owned(root) else {
        return false;
    };
    let view = open.view.clone();
    if !has_keys(root, window, cx) || keystroke.modifiers.modified() {
        return false;
    }
    let key = keystroke.key.as_str();
    // A menu whose place went (the words changed another way) closes, and takes no key.
    if place(root, cx).is_none() {
        root.pages.sessions.note.slash.close();
        cx.notify();
        return false;
    }
    // With only the `/`, Enter ends the line, and the menu goes with the line's end.
    if key == "enter"
        && let Some(Open {
            stage: Stage::Menu { moved: false, .. },
            ..
        }) = owned(root)
        && typed(root, cx).is_some_and(|(letters, ..)| letters.is_empty())
    {
        root.pages.sessions.note.slash.close();
        cx.notify();
        return false;
    }
    let Some(open) = owned_mut(root) else {
        return false;
    };
    match key {
        "escape" => {
            let in_menu = matches!(open.stage, Stage::Menu { .. });
            let at = place(root, cx).map(|(range, _)| range.start);
            root.pages.sessions.note.slash.close();
            if !in_menu && let Some(at) = at {
                note::place_caret(root, &view, at, window, cx);
            }
        }
        "up" | "down" => match &mut open.stage {
            Stage::Menu { highlight, moved } => {
                *moved = true;
                *highlight = step(*highlight, key);
            }
            Stage::Search { highlight, .. } => *highlight = step(*highlight, key),
            Stage::Npc { .. } => {}
        },
        "enter" => match &open.stage {
            Stage::Menu { highlight, .. } => {
                let highlight = *highlight;
                choose_command(root, &view, highlight, window, cx);
            }
            Stage::Search {
                highlight, query, ..
            } => {
                let (highlight, query) = (*highlight, query.clone());
                choose_result(root, &view, &query, highlight, window, cx);
            }
            // Enter saves from the note or the card's own background; a focused control of
            // the card (a Reroll, the name field) takes its own Enter.
            Stage::Npc { .. } => {
                if !note::menu_background_has_keyboard(root, window)
                    && !note::has_keyboard(root, &view, window, cx)
                {
                    return false;
                }
                save_npc(root, &view, window, cx);
            }
        },
        _ => return false,
    }
    cx.stop_propagation();
    cx.notify();
    true
}

/// Whether the open menu has the keys now. Its keys are the note's or the menu's own: a key
/// pressed in another control, or while the note is not drawn, goes on as usual.
pub(super) fn has_keys(root: &SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    let Some(open) = owned(root) else {
        return false;
    };
    let in_menu = note::menu_has_keyboard(root, window, cx);
    match open.stage {
        Stage::Menu { .. } | Stage::Npc { .. } => {
            in_menu || note::has_keyboard(root, &open.view, window, cx)
        }
        Stage::Search { .. } => in_menu,
    }
}

/// The highlight after Up or Down.
fn step(highlight: usize, key: &str) -> usize {
    if key == "up" {
        highlight.saturating_sub(1)
    } else {
        highlight + 1
    }
}

/// The command's letters after the `/`, the bytes of the `/` and the letters (of the whole
/// note), and the note's words, from the draft at the menu's kept place and the editor's caret
/// of the same revision; `None` when that place went, the caret is of other words, or the place
/// no longer starts with `/`.
fn typed(root: &SplatRoot, cx: &gpui::App) -> Option<(String, Range<usize>, Snapshot)> {
    let (range, now) = place(root, cx)?;
    let (revision, caret) = owned(root)?.owner.read(cx).whole_caret()?;
    if revision != now.revision {
        return None;
    }
    let words: &str = &now.words;
    let caret = caret.max(range.start + 1);
    if !words[range.start..].starts_with('/') || caret > words.len() {
        return None;
    }
    let letters = slice(words, range.start + 1..caret).to_owned();
    Some((letters, range.start..caret, now))
}

/// The open menu's words, as `typed` reads them (tests).
#[cfg(test)]
pub(super) fn menu_words(root: &SplatRoot, cx: &gpui::App) -> Option<String> {
    typed(root, cx).map(|(_, _, now)| now.words.to_string())
}

/// A command chosen: its letters leave the note, and its stage opens.
pub(super) fn choose_command(
    root: &mut SplatRoot,
    view: &NoteView,
    highlight: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some((letters, range, words)) = typed(root, cx) else {
        root.pages.sessions.note.slash.close();
        return;
    };
    let Some(found) = rules::commands(&letters) else {
        root.pages.sessions.note.slash.close();
        return;
    };
    let Some(command) = found.get(highlight.min(found.len() - 1)) else {
        return;
    };
    let search = command.search;
    // The command's words go (read against the draft just now); its link takes their place
    // later.
    let mut now = words.words.to_string();
    now.replace_range(range.clone(), "");
    root.app.sessions.gv_note_own(now, range.start);
    note::show(root, view, window, cx);
    // The result goes where the command was: a place kept from the draft after this write.
    let place = root.app.sessions.gv_note_snapshot().and_then(|now| {
        root.app
            .sessions
            .gv_note_place(now.revision, range.start..range.start)
    });
    let Some(place) = place else {
        root.pages.sessions.note.slash.close();
        return;
    };
    let stage = if search {
        Stage::Search {
            query: String::new(),
            highlight: 0,
            focus: true,
        }
    } else {
        match root.app.lookup.index() {
            Some(index) => match rules::roll(&index) {
                Ok(npc) => Stage::Npc {
                    npc: Some(npc),
                    error: None,
                    rerolled: Default::default(),
                },
                Err(error) => Stage::Npc {
                    npc: None,
                    error: Some(error),
                    rerolled: Default::default(),
                },
            },
            None => Stage::Npc {
                npc: None,
                error: None,
                rerolled: Default::default(),
            },
        }
    };
    if let Some(open) = owned_mut(root) {
        open.stage = stage;
        open.place = place;
    }
}

/// A search result chosen: its link goes where the `/` was.
fn choose_result(
    root: &mut SplatRoot,
    view: &NoteView,
    query: &str,
    highlight: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    let (found, _) = rules::search(&index, query);
    if let Some((_, _, link)) = found.get(highlight.min(found.len().saturating_sub(1))) {
        insert_link(root, view, link, window, cx);
    }
}

/// `Save`: the rolled NPC goes to the World, and its link to the note.
fn save_npc(
    root: &mut SplatRoot,
    view: &NoteView,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let index = root.app.lookup.index();
    let Some(Open {
        stage: Stage::Npc { npc: Some(npc), .. },
        ..
    }) = owned(root)
    else {
        return;
    };
    let npc = npc.clone();
    // The place the link goes, read against the draft right before the NPC is saved: a stale
    // one closes the menu, and nothing is saved.
    if place(root, cx).is_none() {
        root.pages.sessions.note.slash.close();
        cx.notify();
        return;
    }
    match root.app.sessions.gv_save_npc(&npc, index.as_deref()) {
        Ok(link) => insert_link(root, view, &link, window, cx),
        Err(problem) => {
            if let Some(Open {
                stage: Stage::Npc { error, .. },
                ..
            }) = owned_mut(root)
            {
                *error = Some(problem);
            }
        }
    }
}

fn insert_link(
    root: &mut SplatRoot,
    view: &NoteView,
    link: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    // The place the command was, while the words are the ones it was kept from; else the menu
    // closes and no word changes.
    let place = place(root, cx);
    root.pages.sessions.note.slash.close();
    let Some((range, now)) = place else {
        cx.notify();
        return;
    };
    let mut words = now.words.to_string();
    words.insert_str(range.start, link);
    root.app
        .sessions
        .gv_note_own(words, range.start + link.len());
    note::show(root, view, window, cx);
}

fn id(words: impl std::fmt::Display) -> ElementId {
    ElementId::Name(SharedString::from(words.to_string()))
}

fn row(
    element: ElementId,
    icon: Option<&'static str>,
    word: String,
    hint: String,
    selected: bool,
) -> kit::Row {
    let c = colors();
    kit::Row::new(element, word.clone())
        .height(theme::XXL)
        .selected(selected)
        .children(icon.map(|icon| kit::icon(icon, Type::Body, c.muted)))
        .child(
            div()
                .flex()
                .flex_row()
                .min_w_0()
                .items_baseline()
                .child(kit::text(Type::Body, c.text, word).flex_none())
                .child(kit::text::one_line(Type::Small, c.muted, hint).min_w_0()),
        )
}

/// The open menu, over the note, while it belongs to this note and view.
pub(crate) fn render(
    root: &mut SplatRoot,
    view: &NoteView,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let open = owned(root).filter(|open| open.view == *view)?;
    let c = colors();
    // A menu whose place went (the words changed another way) closes.
    let Some((place_range, _)) = place(root, cx) else {
        root.pages.sessions.note.slash.close();
        return None;
    };
    let content: AnyElement = match &open.stage {
        Stage::Menu { highlight, .. } => {
            let highlight = *highlight;
            let (letters, _, _) = typed(root, cx)?;
            let found = rules::commands(&letters)?;
            let highlight = highlight.min(found.len() - 1);
            div()
                .flex()
                .flex_col()
                .children(found.into_iter().enumerate().map(|(row_at, command)| {
                    let view = view.clone();
                    row(
                        id(format!("slash-command-{}", command.word)),
                        Some(command.icon),
                        command.word.to_owned(),
                        format!(" · {}", command.hint),
                        row_at == highlight,
                    )
                    .on_click(cx.listener(move |root, _, window, cx| {
                        choose_command(root, &view, row_at, window, cx);
                        cx.notify();
                    }))
                }))
                .into_any_element()
        }
        Stage::Search {
            query,
            highlight,
            focus,
        } => {
            let (query, highlight, focus) = (query.clone(), *highlight, *focus);
            let field = kit::TextField::new("slash-search", query.clone())
                .search()
                .name("Search to link")
                .placeholder("Search to link")
                .focus(focus)
                .on_change(cx.listener(|root, words: &str, _, cx| {
                    if let Some(Open {
                        stage:
                            Stage::Search {
                                query,
                                highlight,
                                focus,
                            },
                        ..
                    }) = owned_mut(root)
                    {
                        words.clone_into(query);
                        *highlight = 0;
                        *focus = false;
                    }
                    cx.notify();
                }));
            if focus
                && let Some(Open {
                    stage: Stage::Search { focus, .. },
                    ..
                }) = owned_mut(root)
            {
                *focus = false;
            }
            let mut column = div().flex().flex_col().gap(XS).child(field);
            match root.app.lookup.index() {
                None => column = column.child(kit::text(Type::Body, c.muted, "Reading content…")),
                Some(_) if query.trim().is_empty() => {
                    column = column.child(kit::text(
                        Type::Small,
                        c.muted,
                        "Type a name, a heading or words from a note.",
                    ));
                }
                Some(index) => {
                    let (found, all) = rules::search(&index, &query);
                    if found.is_empty() {
                        column = column.child(kit::text(
                            Type::Body,
                            c.muted,
                            "Nothing found. Check the spelling, or try fewer words.",
                        ));
                    } else {
                        let highlight = highlight.min(found.len() - 1);
                        let shown = found.len();
                        for (row_at, (name, detail, _)) in found.into_iter().enumerate() {
                            let (query, view) = (query.clone(), view.clone());
                            column = column.child(
                                row(
                                    id(format!("slash-result-{row_at}")),
                                    None,
                                    name,
                                    format!(" · {detail}"),
                                    row_at == highlight,
                                )
                                .on_click(cx.listener(
                                    move |root, _, window, cx| {
                                        choose_result(root, &view, &query, row_at, window, cx);
                                        cx.notify();
                                    },
                                )),
                            );
                        }
                        if all > shown {
                            column = column.child(kit::text(
                                Type::Small,
                                c.muted,
                                format!(
                                    "The best {shown} of {all}. Type more words to narrow them."
                                ),
                            ));
                        }
                    }
                }
            }
            column.into_any_element()
        }
        Stage::Npc {
            npc,
            error,
            rerolled,
        } => {
            let can_undo_reroll = rerolled.can_undo();
            let (saves, discards) = (view.clone(), view.clone());
            let mut column = div().flex().flex_col().gap(S);
            match npc {
                Some(npc) => {
                    column = column.children(crate::gui::pages::world::panes::npc_parts(
                        ("slash-npc-name", "slash-npc-reroll"),
                        npc,
                        cx.listener(|root, words: &str, _, cx| {
                            if let Some(Open {
                                stage:
                                    Stage::Npc {
                                        npc: Some(npc),
                                        rerolled,
                                        ..
                                    },
                                ..
                            }) = owned_mut(root)
                            {
                                npc.rename(words);
                                rerolled.end();
                            }
                            cx.notify();
                        }),
                        // Enter in the name field saves, as Enter in the note does.
                        Some(Box::new({
                            let (saves, owner) = (view.clone(), cx.entity().downgrade());
                            move |window: &mut Window, cx: &mut gpui::App| {
                                let _ = owner.update(cx, |root, cx| {
                                    save_npc(root, &saves, window, cx);
                                    cx.notify();
                                });
                            }
                        })),
                        |part| {
                            Box::new(cx.listener(move |root, _: &gpui::ClickEvent, _, cx| {
                                reroll_part(root, part);
                                cx.notify();
                            }))
                        },
                    ));
                    column = column.child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(S)
                            .child(
                                kit::Button::primary("slash-npc-save", "Save to World")
                                    .density(theme::Density::Read)
                                    .on_click(cx.listener(move |root, _, window, cx| {
                                        save_npc(root, &saves, window, cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                kit::Button::secondary("slash-npc-again", "Reroll all")
                                    .density(theme::Density::Read)
                                    .on_click(cx.listener(move |root, _, window, cx| {
                                        reroll(root);
                                        let _ = window;
                                        cx.notify();
                                    })),
                            )
                            .when(can_undo_reroll, |row| {
                                row.child(
                                    crate::gui::pages::world::panes::undo_reroll_button(
                                        "slash-npc-undo-reroll",
                                    )
                                    .on_click(cx.listener(
                                        |root, _, _, cx| {
                                            undo_reroll(root);
                                            cx.notify();
                                        },
                                    )),
                                )
                            })
                            .child(
                                kit::Button::quiet("slash-npc-discard", "Discard")
                                    .density(theme::Density::Read)
                                    .on_click(cx.listener(move |root, _, window, cx| {
                                        let at = place(root, cx).map(|(range, _)| range.start);
                                        root.pages.sessions.note.slash.close();
                                        if let Some(at) = at {
                                            note::place_caret(root, &discards, at, window, cx);
                                        }
                                        cx.notify();
                                    })),
                            ),
                    );
                }
                None if error.is_none() => {
                    column = column.child(kit::text(Type::Body, c.muted, "Reading content…"));
                }
                None => {}
            }
            if let Some(error) = error {
                column = column.child(kit::Message::new(kit::Tone::Error, error.clone()));
            }
            column.into_any_element()
        }
    };
    let focus = note::menu_focus(root, cx);
    let owner = cx.entity().downgrade();
    let layer = kit::raised()
        .relative()
        .track_focus(&focus)
        // The note under the menu takes no press meant for the menu.
        .occlude()
        .w(MENU_WIDTH)
        .p(S)
        .child(content)
        // A press outside closes the menu and does nothing else (the kit's one path for every
        // layer); what was typed stays as it is.
        .child(kit::menu::dismiss_outside(move |_, cx| {
            let _ = owner.update(cx, |root, cx| {
                root.pages.sessions.note.slash.close();
                cx.notify();
            });
        }));
    // Under the `/`, or above it when the window has no room below: the
    // place where the `/` was last drawn. Before the note has drawn it, at the note's top.
    let place = note::bounds_at(root, view, place_range.start, cx);
    Some(match place {
        Some(place) => gpui::deferred(
            gpui::anchored()
                .attach(place, gpui::Anchor::BottomLeft)
                .anchor(gpui::Anchor::TopLeft)
                .offset(gpui::point(px(0.0), XS))
                // Ctrl+F finds only in the open menu (`kit::find`).
                .child(kit::find::layer_start())
                .child(layer),
        )
        .with_priority(1)
        .into_any_element(),
        None => layer.absolute().top(L * 2.0).left(M).into_any_element(),
    })
}

/// One part of the menu's NPC rolled again; the others stay.
fn reroll_part(root: &mut SplatRoot, part: splat_content_ui::npc_generator::Part) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    let tables = index.npc_tables();
    if let Some(Open {
        stage:
            Stage::Npc {
                npc: Some(npc),
                error,
                rerolled,
            },
        ..
    }) = owned_mut(root)
    {
        rerolled.end();
        *error = npc
            .apply_fresh(splat_content_ui::npc_generator::Move::Reroll(part), &tables)
            .err();
    }
}

fn reroll(root: &mut SplatRoot) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    if let Some(Open {
        stage: Stage::Npc {
            npc,
            error,
            rerolled,
        },
        ..
    }) = owned_mut(root)
    {
        match rules::roll(&index) {
            Ok(rolled) => {
                match npc.replace(rolled) {
                    Some(before) => rerolled.rerolled(before),
                    None => rerolled.end(),
                }
                *error = None;
            }
            Err(problem) => *error = Some(problem),
        }
    }
}

/// `Undo reroll all` in the menu: the NPC from before the last `Reroll all`.
fn undo_reroll(root: &mut SplatRoot) {
    if let Some(Open {
        stage: Stage::Npc {
            npc,
            error,
            rerolled,
        },
        ..
    }) = owned_mut(root)
        && let Some(before) = rerolled.take()
    {
        *npc = Some(before);
        *error = None;
    }
}
