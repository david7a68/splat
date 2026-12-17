//! Canvas controls stay outside the scroll plane. The same card picker
//! reveals a hidden card and chooses the far end of a new arrow.
use super::{
    Discarded, Input, Mode, Proposal, Purpose, State, actions, board, properties, selected, title,
};
use crate::design::memo::Revision;
use crate::design::outcome::{Messages, PaneFrame};
use crate::gui::theme::{Density, S, XS};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, Window, div, px};
use splat_content::matching::choices::ChoiceList;
use std::rc::Rc;

pub(super) const TABS: &str = "campaign-canvas-tabs";

/// Search the board once per revision, then use the name index as the DM types.
#[derive(Default)]
pub(super) struct Cards {
    source: Option<(Revision, Option<u64>)>,
    choices: ChoiceList<String>,
    rows: Vec<(String, String, String)>,
}

fn index_cards(root: &mut SplatRoot) {
    let Some(board) = board(root) else { return };
    let source = (
        board.revision(),
        root.app.lookup.index().map(|i| i.generation()),
    );
    if root.pages.canvas.cards.source == Some(source) {
        return;
    }
    let mut rows = Vec::with_capacity(board.cards().len());
    let choices = ChoiceList::new(board.cards().iter().map(|card| {
        let name = title(root, &card.id);
        let kind = super::note::card_type(root, &card.id);
        let words = format!(
            "{name}\n{}\n{}",
            card.file,
            kind.as_deref().unwrap_or_default()
        );
        let position = format!("{} · {}, {}", card.file, card.x, card.y);
        let detail = match kind {
            Some(kind) => format!("{kind} · {position}"),
            None => position,
        };
        rows.push((card.id.clone(), name, detail));
        (card.id.clone(), words, None)
    }));
    root.pages.canvas.cards = Cards {
        source: Some(source),
        choices,
        rows,
    };
}

fn switch(root: &mut SplatRoot, name: String) {
    let state = &mut root.pages.canvas;
    state.load(name);
}

fn names(root: &SplatRoot) -> Option<(Revision, &ChoiceList<String>)> {
    let names = &root.pages.canvas.name_choices;
    Some((names.revision(), names))
}

fn tabs(
    root: &SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let state = &root.pages.canvas;
    let Some(current) = &state.active.current else {
        return div().into_any_element();
    };
    // Beyond a handful of open boards, switching is always by name.
    if state.names.len() <= 6 {
        let chosen = state.names.iter().position(|s| s == current).unwrap_or(0);
        let names = state.names.clone();
        let tabs = kit::Segmented::new(TABS, names.clone(), chosen)
            .small()
            .on_select(cx.listener(move |root, i: &usize, _, cx| {
                switch(root, names[*i].clone());
                cx.notify();
            }));
        if tabs.width(window) <= width {
            return tabs.into_any_element();
        }
        tabs.in_menu(window, cx);
    }
    let choices = kit::picker::Indexed::new(names);
    kit::Picker::new("canvas-switch", "Choose canvas", choices, cx)
        .chosen(current.clone(), Some(current.clone()))
        .one_line()
        .width(width)
        .on_pick(|root, pick, _, cx| {
            if let kit::Pick::Row(name) = pick {
                switch(root, name);
                cx.notify();
            }
            kit::Answer::Took
        })
        .into_any_element()
}

pub(super) fn name(root: &mut SplatRoot) {
    root.pages.canvas.reset();
    root.pages.canvas.mode = Mode::Form {
        purpose: Purpose::Field(Input::Name),
        focus: true,
    };
}

fn endpoint(root: &SplatRoot, board: &str, id: &str) -> String {
    let state = &root.pages.canvas;
    if let Some(card) = state
        .active
        .open
        .get(board)
        .and_then(|tab| tab.board.card(id))
    {
        if state.active.current.as_deref() == Some(board) {
            return title(root, id);
        }
        return card.file.trim_end_matches(".md").to_owned();
    }
    "Missing card".into()
}

/// Keep a draft recoverable even if either endpoint (or the board) is gone.
fn parked(root: &SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let state = &root.pages.canvas;
    let editing = match &state.mode {
        Mode::Form { purpose, .. } => Some(purpose.field()),
        _ => None,
    };
    // Arrows and orphaned names sort last. At most one entry is the label currently on screen.
    let last = state
        .pending
        .keys()
        .rev()
        .find(|key| Some(*key) != editing)?;
    let resume = match last {
        Input::Arrow { .. } => "Resume arrow",
        Input::RemovedName(..) => "Resume draft",
        _ => return None,
    };
    let mut menu = kit::MenuButton::new(
        "canvas-arrows",
        kit::Button::quiet("canvas-resume", resume)
            .compact()
            .icon_after(icons::DOWN),
    );
    if kit::menu::is_open(&"canvas-arrows".into(), window, cx) {
        for (key, words) in state.pending.iter() {
            if Some(key) == editing {
                continue;
            }
            let detail = match key {
                Input::Arrow {
                    board, from, to, ..
                } => format!(
                    "{} → {} · {board}",
                    endpoint(root, board, from),
                    endpoint(root, board, to)
                ),
                Input::RemovedName(name, _) => format!("Name for removed canvas · {name}"),
                _ => continue,
            };
            let field = key.clone();
            let label = match words.words() {
                "" => "Clear label".to_owned(),
                words => words.to_owned(),
            };
            menu = menu.item(
                kit::MenuItem::keyed(format!("draft-{field:?}"), label)
                    .detail(detail)
                    .on_click(kit::clicked(cx, move |root| {
                        root.pages.canvas.resume(field.clone());
                    })),
            );
        }
    }
    Some(kit::h_flex().flex_none().child(menu).into_any_element())
}

fn submit(root: &mut SplatRoot) {
    let state = &mut root.pages.canvas;
    let note = match &state.mode {
        Mode::Form {
            purpose: Purpose::WithNote(note),
            ..
        } => Some(note.clone()),
        _ => None,
    };
    match state.submit(None) {
        Ok(()) => {
            if let Some(note) = note {
                super::from_world(root, &note);
            }
        }
        Err(reason) => state.error = Some(reason),
    }
}

fn form(
    root: &mut SplatRoot,
    field: Input,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let state = &root.pages.canvas;
    let (heading, label, commit) = match &field {
        Input::Name => {
            let title = match &state.mode {
                Mode::Form {
                    purpose: Purpose::WithNote(note),
                    ..
                } => format!("New canvas for {}", note.name),
                _ => "New canvas".to_owned(),
            };
            (title, "Canvas name", "Create canvas")
        }
        Input::RemovedName(name, _) => (
            format!("Name for removed canvas · {name}"),
            "Canvas name",
            "Rename",
        ),
        Input::Rename(name) => (format!("Rename {name}"), "Canvas name", "Rename"),
        Input::Arrow {
            board,
            from,
            to,
            edge,
        } => (
            format!(
                "{} → {}",
                endpoint(root, board, from),
                endpoint(root, board, to)
            ),
            "Arrow label (optional)",
            if edge.is_some() {
                "Save label"
            } else {
                "Add arrow"
            },
        ),
    };
    let missing = field.missing(state);
    let words = field.words(state);
    let base = field.saved(state);
    let conflict = field.conflict(state);
    let can_submit = conflict.is_none() && !missing;
    let placeholder = if words.is_empty()
        && (conflict.is_some() || missing)
        && matches!(field, Input::Arrow { edge: Some(_), .. })
    {
        "Clear label"
    } else {
        label
    };
    let enter = cx.weak_entity();
    let leave = cx.weak_entity();
    let input = kit::TextField::new("canvas-input", words)
        .name(label)
        .placeholder(placeholder)
        .focus(focus)
        .focus_selected(focus && (missing || !state.pending.contains_key(&field)))
        .on_change(kit::on_edit(
            cx,
            move |root: &mut SplatRoot, words: &str| {
                let state = &mut root.pages.canvas;
                if let Mode::Form { purpose, .. } = &state.mode {
                    let field = purpose.field();
                    state.active.discarded.owner_changed(field);
                    let pending = Rc::make_mut(&mut state.pending);
                    if words.is_empty()
                        && matches!(field, Input::Name | Input::Arrow { edge: None, .. })
                        && !missing
                    {
                        pending.remove(field);
                    } else {
                        let draft = pending.entry(field.clone()).or_insert_with(|| {
                            if matches!(field, Input::Arrow { edge: Some(_), .. }) {
                                Proposal::Label {
                                    words: String::new(),
                                    base: base.clone(),
                                }
                            } else {
                                Proposal::Words(String::new())
                            }
                        });
                        match draft {
                            Proposal::Label { words: text, .. } | Proposal::Words(text) => {
                                words.clone_into(text)
                            }
                        }
                    }
                    state.error = None;
                }
            },
        ))
        .on_enter(move |_, cx| {
            if !can_submit {
                return;
            }
            let _ = enter.update(cx, |root, cx| {
                submit(root);
                cx.notify();
            });
        })
        .on_escape(move |_, cx| {
            let _ = leave.update(cx, |root, cx| {
                super::cancel(root);
                cx.notify();
            });
        });
    let back = kit::Button::quiet("canvas-cancel", "Cancel")
        .compact()
        .hint("Keep the draft for next time")
        .on_click(kit::clicked(cx, super::cancel));
    let form = kit::v_flex()
        .gap(XS)
        .flex_none()
        .child(kit::secondary_text(heading.clone()).truncate())
        .child(input);
    let discard = move |root: &mut SplatRoot| {
        let state = &mut root.pages.canvas;
        if let Some(proposal) = Rc::make_mut(&mut state.pending).remove(&field) {
            state.active.discarded.record(Discarded {
                field: field.clone(),
                proposal,
                name: heading.clone(),
            });
        }
        super::cancel(root);
    };
    if let Some(saved) = conflict {
        let current = if saved.is_empty() { "No label" } else { &saved };
        let message = kit::Message::new(kit::Tone::Warning, format!("On disk · {current}"))
            .small()
            .draft_choices(
                ("canvas-keep", "Use mine"),
                ("canvas-disk", "Use disk"),
                kit::outcome::DraftRisk::Undo,
                cx.listener(move |root, choice, _, cx| {
                    match choice {
                        crate::design::DraftChoice::Discard => discard(root),
                        crate::design::DraftChoice::Keep => {
                            let state = &mut root.pages.canvas;
                            state.error = state.submit(Some(&saved)).err();
                        }
                    }
                    cx.notify();
                }),
            );
        return form.child(message).child(back).into_any_element();
    }
    if missing {
        return form
            .child(
                kit::Message::new(
                    kit::Tone::Warning,
                    "Missing from the canvas. Copy or discard this draft.",
                )
                .small()
                .action(back)
                .action(
                    kit::Button::destructive("canvas-discard", "Discard draft")
                        .compact()
                        .on_click(kit::clicked(cx, discard)),
                ),
            )
            .into_any_element();
    }
    let ok = kit::Button::primary("canvas-submit", commit)
        .compact()
        .on_click(kit::clicked(cx, submit));
    form.child(kit::button::inline_form_actions(back, ok))
        .into_any_element()
}

const REMOVE: &str = "Remove from canvas";

/// Delete and Undo add both take away the card that held the keyboard.
fn after_removal(state: &mut State, next: Option<String>) {
    let Some(tab) = state.tab_mut() else { return };
    tab.selection.clone_from(&next);
    state.reset();
    if let Some(next) = next {
        state.active.viewport.return_to(&next);
    } else {
        state.active.viewport.focus_add();
    }
}

pub(super) fn remove(root: &mut SplatRoot, id: &str, revision: Revision) {
    let state = &mut root.pages.canvas;
    // A context menu can remove a card other than the selected one.
    // Close only the work that needs it. The label draft stays with its pair.
    let needs_card = match &state.mode {
        Mode::Form { purpose, .. } => matches!(
            purpose.field(), Input::Arrow { from, to, .. } if from == id || to == id
        ),
        Mode::Search {
            placement: super::Placement::Reconnect(target),
            ..
        } => target == id,
        _ => false,
    };
    let Some(tab) = state.tab_mut() else { return };
    if tab.board.revision() != revision {
        return;
    }
    let next = super::viewport::neighbour(&tab.board, id, None);
    match tab.board.remove_card(id) {
        Ok(()) => {
            if tab.selection.as_deref() == Some(id) || needs_card || tab.selection.is_none() {
                after_removal(state, next);
            } else if let Some(id) = tab.selection.clone()
                && matches!(state.mode, Mode::Browse | Mode::Editing(_))
            {
                state.active.viewport.return_to(&id);
            }
        }
        Err(why) => state.error = Some(why),
    }
}

#[derive(Clone, Copy)]
enum CopyNote {
    Words,
    File,
    Link,
}

impl CopyNote {
    fn copy(
        self,
        root: &SplatRoot,
        owner: &super::Subject,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Result<kit::Copied<super::Subject>, String> {
        let changed = || "The note changed. Open its menu again.".to_owned();
        let (campaign, index) = super::super::world::world(root).ok_or_else(changed)?;
        let at = super::resolved(root, &owner.card).ok_or_else(changed)?;
        let item = &index.items[at];
        if super::Subject::new(root, &owner.card, &campaign, item) != *owner {
            return Err(changed());
        }
        let text = match self {
            Self::Words => {
                let held = root
                    .app
                    .world_notes
                    .texts()
                    .held_view(&campaign, &owner.file);
                super::note::card_words(item, held.as_ref()).to_owned()
            }
            Self::File => {
                return kit::Copied::file(
                    owner.clone(),
                    campaign.path.join(owner.file.path()),
                    window,
                    cx,
                );
            }
            Self::Link => crate::gui::links::written_link(
                &index,
                at,
                None,
                splat_content_ui::note_editor::LinkContext::Prose,
            )?
            .text()
            .to_owned(),
        };
        Ok(kit::Copied::write(owner.clone(), text, window, cx))
    }
}

pub(super) fn card_menu(
    root: &SplatRoot,
    menu: gpui::ElementId,
    id: &str,
    revision: Revision,
    cx: &Context<SplatRoot>,
) -> kit::LayerMenu {
    let mut layer = kit::LayerMenu::new(menu);
    let owner = super::Subject::current(root, id);
    for (action, label, icon) in [
        (CopyNote::Words, "Copy note", icons::COPY),
        (CopyNote::File, "Copy note file", icons::DOCUMENT),
        (CopyNote::Link, "Copy note link", icons::LINK),
    ] {
        let item = kit::MenuItem::new(label).icon(icon);
        layer = layer.item(match owner.clone() {
            Some(owner) => item.on_click(cx.listener(move |root, _, window, cx| {
                match action.copy(root, &owner, window, cx) {
                    Ok(receipt) => root.pages.canvas.copied = Some(receipt),
                    Err(reason) => super::error(root, reason),
                }
                cx.notify();
            })),
            None => item.blocked(Some("Reconnect the note first.")),
        });
    }
    let id = id.to_owned();
    layer.item(
        kit::MenuItem::new(REMOVE)
            .removal()
            .rule_before()
            .on_click(kit::clicked(cx, move |root| remove(root, &id, revision))),
    )
}

pub(super) fn draw_arrow(
    root: &mut SplatRoot,
    id: &str,
    keyboard: bool,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let state = &mut root.pages.canvas;
    let Some(tab) = state.tab_mut() else { return };
    if tab.board.card(id).is_none() || tab.board.cards().len() < 2 {
        return;
    }
    tab.selection = Some(id.to_owned());
    state.reset();
    state.mode = Mode::Target;
    if keyboard {
        kit::picker::open("canvas-cards", window, cx);
    }
}

fn card_controls(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let picking = super::connect_mode(root);
    let label = if picking { "Choose target" } else { "Cards" };
    let mut choices = kit::picker::Indexed::new(|root: &SplatRoot| {
        let cards = &root.pages.canvas.cards;
        Some((cards.source?, &cards.choices))
    })
    .row_at(|root, at| {
        let (key, words, detail) = &root.pages.canvas.cards.rows[at];
        kit::PickerRow {
            key: key.clone(),
            words: words.clone().into(),
            detail: Some(kit::picker::Detail::Words(detail.clone().into())),
        }
    });
    if picking && let Some(id) = selected(root) {
        choices = choices.excluding(id.to_owned());
    }
    let picker = kit::Picker::new("canvas-cards", label, choices, cx)
        .one_line()
        .search_name("Find by name, type or file")
        .choices_width(crate::gui::theme::FORM_WIDTH)
        .chosen(if picking { "Target" } else { label }, None)
        .density(Density::Read)
        .width(px(84.))
        .on_pick(|root, pick, _, cx| {
            if let kit::Pick::Row(id) = pick {
                super::jump(root, None, &id);
                cx.notify();
            }
            kit::Answer::Took
        });
    let mut row = kit::wrapping_row().gap_x(S).gap_y(XS).flex_none();
    let add = if matches!(root.pages.canvas.mode, Mode::Search { .. }) {
        kit::Button::quiet("canvas-cancel", "Cancel")
            .icon(icons::CLOSE)
            .reserve_label("Add note")
            .on_click(kit::clicked(cx, super::cancel))
    } else {
        let focus = kit::focus::own_stop(&"canvas-add".into(), window, cx);
        if root.pages.canvas.active.viewport.take_add() {
            window.focus(&focus, cx);
        }
        kit::Button::quiet("canvas-add", "Add note")
            .track(&focus)
            .reserve_label("Cancel")
            .icon(icons::ADD)
            .hint("Double-click empty space to choose where the card goes.")
            .on_click(kit::clicked(cx, super::add_note))
    };
    row = row.child(add.compact());
    if let Some(board) = board(root)
        && !board.cards().is_empty()
    {
        row = row.child(picker);
        let overview = matches!(root.pages.canvas.mode, Mode::Overview(_));
        let toggle = kit::clicked(cx, |root: &mut SplatRoot| {
            if matches!(root.pages.canvas.mode, Mode::Overview(_)) {
                super::cancel(root);
            } else {
                root.pages.canvas.reset();
                root.pages.canvas.mode = Mode::Overview(Box::default());
            }
        });
        let hint = "See the layout. Choose a card to read it.";
        row = if width < px(320.) {
            row.child(
                kit::IconButton::new("canvas-overview", icons::SCREEN, "Overview")
                    .toggled(overview)
                    .hint(hint)
                    .on_click(toggle),
            )
        } else {
            row.child(
                kit::Button::quiet("canvas-overview", "Overview")
                    .compact()
                    .icon(icons::SCREEN)
                    .selected(overview)
                    .hint(hint)
                    .on_click(toggle),
            )
        };
        if overview || matches!(root.pages.canvas.mode, Mode::Search { .. }) {
            return row.into_any_element();
        }
        if let Some(id) = selected(root) {
            if let Some(card) = board.card(id)
                && !root.pages.canvas.active.viewport.title_visible(card)
            {
                let key = id.to_owned();
                let name = title(root, id);
                row = row.child(
                    div().max_w(width).min_w_0().child(
                        kit::Link::new("canvas-reveal-source", name.clone())
                            .name(format!("Show selected card · {name}"))
                            .small()
                            .cut()
                            .hint("Show the selected card")
                            .on_click(kit::clicked(cx, move |root| {
                                root.pages.canvas.active.viewport.return_to(&key)
                            })),
                    ),
                );
            }
            let id = id.to_owned();
            let from = id.clone();
            let arrow = if picking {
                kit::Button::quiet("canvas-arrow-cancel", "Cancel")
                    .reserve_label("Draw arrow")
                    .hint(format!("Cancel the arrow from {}", title(root, &id)))
                    .on_click(kit::clicked(cx, super::cancel))
            } else {
                kit::Button::quiet("canvas-arrow", "Draw arrow")
                    .reserve_label("Cancel")
                    .blocked((board.cards().len() < 2).then_some("Add a second note first."))
                    .on_click(
                        cx.listener(move |root, event: &gpui::ClickEvent, window, cx| {
                            draw_arrow(
                                root,
                                &from,
                                matches!(event, gpui::ClickEvent::Keyboard(_)),
                                window,
                                cx,
                            );
                            cx.notify();
                        }),
                    )
            };
            row = row.child(arrow.compact());
            let name = REMOVE;
            let revision = board.revision();
            let hint = format!("Remove {} and its arrows. Keep the note.", title(root, &id));
            let click = kit::clicked(cx, move |root| remove(root, &id, revision));
            if width < px(600.) {
                row = row.child(
                    kit::IconButton::new("canvas-remove", icons::REMOVE, name)
                        .hint(hint)
                        .on_click(click),
                );
            } else {
                row = row.child(
                    kit::Button::quiet("canvas-remove", name)
                        .compact()
                        .hint(hint)
                        .on_click(click),
                );
            }
        }
    }
    row.into_any_element()
}

pub(super) fn render(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if let Mode::Destination { note, focus } = &mut root.pages.canvas.mode {
        const DESTINATION: &str = "canvas-destination";
        if std::mem::take(focus) {
            kit::picker::open(DESTINATION, window, cx);
        }
        let picker = kit::Picker::new(
            DESTINATION,
            "Choose canvas",
            kit::picker::Indexed::new(names),
            cx,
        )
        .chosen("Choose canvas", root.pages.canvas.active.current.clone())
        .search_name("Find a canvas")
        .clear("New canvas…")
        .width(crate::gui::theme::FORM_WIDTH.min(width))
        .on_pick(|root, pick, _, cx| {
            let state = &mut root.pages.canvas;
            let Mode::Destination { note, .. } = &state.mode else {
                return kit::Answer::Took;
            };
            let note = note.clone();
            match pick {
                kit::Pick::Row(name) => {
                    state.load(name);
                    if state.read_error.is_none() {
                        super::from_world(root, &note);
                    }
                }
                kit::Pick::Clear => {
                    state.mode = Mode::Form {
                        purpose: Purpose::WithNote(note),
                        focus: true,
                    }
                }
                kit::Pick::Create(_) => {}
            }
            cx.notify();
            kit::Answer::Took
        });
        return kit::wrapping_row()
            .gap(S)
            .child(kit::secondary_text(format!("Add {} to", note.name)).truncate())
            .child(picker)
            .child(
                kit::Button::quiet("canvas-destination-cancel", "Cancel")
                    .compact()
                    .on_click(kit::clicked(cx, super::cancel)),
            )
            .into_any_element();
    }
    // An unavailable board has no viewport to host its saved label.
    let has_board = board(root).is_some();
    if let Mode::Form { purpose, focus } = &mut root.pages.canvas.mode
        && (!has_board || !matches!(purpose.field(), Input::Arrow { .. }))
    {
        let field = purpose.field().clone();
        let focus = std::mem::take(focus);
        return form(root, field, focus, cx);
    }
    let first = root.pages.canvas.names.is_empty();
    let mut head = kit::h_flex().gap(XS).flex_none();
    let new = kit::Button::quiet("canvas-new", "New canvas")
        .icon(icons::ADD)
        .compact()
        .on_click(kit::clicked(cx, name));
    let space = (width - new.width(window) - Density::Read.control() - S * 2.).max(px(80.));
    if first {
        head = head.child(new);
    } else if width < px(288.) {
        head = head
            .child(tabs(
                root,
                width - Density::Read.control() * 2. - S * 2.,
                window,
                cx,
            ))
            .child(
                kit::IconButton::new("canvas-new", icons::ADD, "New canvas")
                    .on_click(kit::clicked(cx, name)),
            );
    } else {
        head = head.child(tabs(root, space, window, cx)).child(new);
    }
    let reload = kit::clicked(cx, |root: &mut SplatRoot| root.pages.canvas.reload());
    head = if let Some(board) = board(root) {
        let name = board.name().to_owned();
        let revision = board.revision();
        head.child(
            kit::MenuButton::more("canvas-actions", "canvas-more", &name)
                .item(kit::MenuItem::new("Rename canvas…").on_click(kit::clicked(
                    cx,
                    move |root| {
                        let state = &mut root.pages.canvas;
                        if state.active.current.as_ref() == Some(&name) {
                            state.reset();
                            state.mode = Mode::Form {
                                purpose: Purpose::Field(Input::Rename(name.clone())),
                                focus: true,
                            };
                        }
                    },
                )))
                .item(kit::MenuItem::new("Reload canvases").on_click(reload))
                .item(
                    kit::MenuItem::new("Remove canvas")
                        .detail("Keep all World notes")
                        .removal()
                        .rule_before()
                        .on_click(kit::clicked(cx, move |root| {
                            let state = &mut root.pages.canvas;
                            if state
                                .tab()
                                .is_some_and(|tab| tab.board.revision() == revision)
                            {
                                state.error = state.remove_board().err();
                            }
                        })),
                ),
        )
    } else {
        head.child(
            kit::IconButton::new("canvas-reload", icons::REFRESH, "Reload canvases")
                .on_click(reload),
        )
    };
    let mut controls = kit::v_flex().gap(XS).flex_none().child(head);
    if board(root).is_some() {
        if kit::menu::is_open(&"canvas-cards".into(), window, cx) {
            index_cards(root);
        }
        controls = controls.child(card_controls(root, width, window, cx));
    }
    controls = controls.children(parked(root, window, cx));
    controls.into_any_element()
}

/// The label is a temporary layer on the board. The board and its normal
/// toolbar stay put through both steps of drawing an arrow.
pub(super) fn arrow_form(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<(AnyElement, String, String)> {
    let Mode::Form { purpose, focus } = &mut root.pages.canvas.mode else {
        return None;
    };
    let Input::Arrow { from, to, .. } = purpose.field() else {
        return None;
    };
    let (from, to) = (from.clone(), to.clone());
    let field = purpose.field().clone();
    let focus = std::mem::take(focus);
    Some((form(root, field, focus, cx), from, to))
}

fn undo(
    state: &mut State,
    ticket: crate::design::results::Ticket,
    removed: bool,
) -> Result<(), String> {
    if removed {
        let Some(tab) = state.active.removed.last_mut() else {
            return Ok(());
        };
        tab.board.undo(ticket)?;
        if let Some(mut tab) = state.active.removed.pop() {
            let name = tab.board.name().to_owned();
            if let Some(token) = tab.removed_name.take() {
                let pending = Rc::make_mut(&mut state.pending);
                if let Some(proposal) = pending.remove(&Input::RemovedName(name.clone(), token)) {
                    pending.insert(Input::Rename(name.clone()), proposal);
                }
            }
            state.active.open.insert(name.clone(), tab);
            state.switch(Some(name));
        }
        state.reload();
        return Ok(());
    }
    let Some(tab) = state.tab_mut() else {
        return Ok(());
    };
    let before = tab.board.name().to_owned();
    let next = tab
        .selection
        .as_deref()
        .and_then(|id| super::viewport::neighbour(&tab.board, id, None));
    if tab.board.undo(ticket)? {
        state.park_name(&before);
        state.reload();
    } else if before != tab.board.name() {
        state.renamed(before);
    } else if tab
        .selection
        .as_deref()
        .is_some_and(|id| tab.board.card(id).is_none())
    {
        after_removal(state, next);
    } else {
        state.reset();
    }
    Ok(())
}

pub(super) fn footer(
    root: &mut SplatRoot,
    scope: &kit::UndoScope,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let mut lines = Vec::new();
    let state = &root.pages.canvas;
    for why in [&state.read_error, &state.error].into_iter().flatten() {
        lines.push(
            kit::Message::new(kit::Tone::Error, why.clone())
                .small()
                .into_any_element(),
        );
    }
    let frame = PaneFrame::new();
    let mut drafts = Messages::new();
    for shown in state.active.discarded.unscoped(&frame) {
        drafts.kept(shown.outcome(&frame, |draft| {
            use crate::design::outcome::{Done, Verb};
            Done::named(Verb::Discard, &draft.name).undo(()).into()
        }));
    }
    lines.extend(kit::messages::lines(
        "canvas-discarded",
        scope,
        drafts.into_plain(),
        kit::messages::handler(cx, |root, press, _, cx| {
            let state = &mut root.pages.canvas;
            if let Some(ticket) = press.ticket
                && let Ok((draft, ())) = state.active.discarded.undo_by(ticket, |draft| {
                    (!state.pending.contains_key(&draft.field))
                        .then_some(())
                        .ok_or(())
                })
            {
                Rc::make_mut(&mut state.pending).insert(draft.field.clone(), draft.proposal);
                state.resume(draft.field);
                cx.notify();
            }
        }),
    ));
    for (removed, tab) in [(true, state.active.removed.last()), (false, state.tab())] {
        let Some(tab) = tab else { continue };
        if let Some(why) = tab.board.warning() {
            lines.push(
                kit::Message::new(kit::Tone::Warning, why.to_owned())
                    .small()
                    .into_any_element(),
            );
        }
        if let Some(line) = tab.board.result(&frame) {
            let mut messages = Messages::new();
            messages.kept(line);
            lines.extend(kit::messages::lines(
                if removed {
                    "canvas-removal"
                } else {
                    "canvas-result"
                },
                scope,
                messages.into_plain(),
                kit::messages::handler(cx, move |root, press, _, cx| {
                    let state = &mut root.pages.canvas;
                    if let Some(ticket) = press.ticket {
                        state.error = undo(state, ticket, removed).err();
                        cx.notify();
                    }
                }),
            ));
        }
        if removed && state.active.removed.len() > 1 {
            lines.push(
                kit::Button::quiet("canvas-previous-removal", "Other removed canvas")
                    .compact()
                    .on_click(kit::clicked(cx, |root| {
                        let removed = &mut root.pages.canvas.active.removed;
                        if removed.len() > 1 {
                            removed.rotate_right(1);
                        }
                    }))
                    .into_any_element(),
            );
        }
    }
    if let Some(id) = selected(root).map(str::to_owned) {
        lines.extend(properties::result(root, &id, scope, cx));
        lines.extend(actions::creation(root, &id, scope, cx));
    }
    lines
}
