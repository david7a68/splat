//! The controls above a canvas, its short forms and its results.
use super::{Field, Mode, SavedWords, Subject, board, properties, selected, title};
use crate::canvas::{Card, Clip, Content, Edge, Frame, Side};
use crate::design::memo::Revision;
use crate::gui::theme::{Density, FORM_WIDTH, ICON_SLOT, S, Type, XS};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, Window, div, px};
use splat_content::matching::choices::ChoiceList;
use std::collections::{HashMap, HashSet};

pub(super) const TABS: &str = "campaign-canvas-tabs";
pub(super) const CARDS: &str = "canvas-cards";
pub(super) const MOVE: &str = "canvas-move-end";
pub(super) const SIDES: [Option<Side>; 5] = [
    None,
    Some(Side::Left),
    Some(Side::Right),
    Some(Side::Top),
    Some(Side::Bottom),
];

pub(super) fn side_name(side: Side) -> &'static str {
    match side {
        Side::Left => "Left",
        Side::Right => "Right",
        Side::Top => "Top",
        Side::Bottom => "Bottom",
    }
}

pub(super) const CARDS_WIDTH: Pixels = px(112.);
const REMOVE: &str = "Remove from canvas";

#[derive(Default)]
pub(super) struct Cards {
    source: Option<(Revision, Option<u64>)>,
    choices: ChoiceList<String>,
    rows: Vec<kit::PickerRow<String>>,
    // Only the second and later equal arrows need a number.
    parallel: HashMap<String, usize>,
}

fn list_names(app: &crate::Splat, cards: &[&Card]) -> Vec<(String, String)> {
    let index = app.lookup.index();
    let mut names = Vec::with_capacity(cards.len());
    let mut folder_of = index.as_ref().map(|index| index.shared_folders());
    let mut common = HashMap::<&str, (&str, Option<usize>)>::new();
    for card in cards {
        let note = index.as_ref().zip(super::resolve(app, card));
        let title = note.map_or_else(
            || card.caption(),
            |(index, at)| index.items[at].entry.name.as_str(),
        );
        let folder = note.and_then(|(_, at)| folder_of.as_mut()?(at));
        let name = match (&card.content, title.trim()) {
            (Content::Group { .. }, "") => "Unnamed group",
            (Content::Text(words), _) if words.trim().is_empty() => "Empty card",
            (_, "") => "Empty card",
            (_, name) => name,
        };
        if let Some(folder) = folder {
            // The suffix shared by every folder is the shortest match with the first.
            let (first, length) = common.entry(name).or_insert((folder, None));
            if *first != folder {
                let pairs = folder.rsplit('/').zip(first.rsplit('/'));
                let count = pairs.take_while(|(a, b)| a == b).count();
                *length = Some(length.unwrap_or(count).min(count));
            }
        }
        names.push((name, folder));
    }
    let mut groups = HashMap::<String, Vec<usize>>::new();
    let mut shown = Vec::with_capacity(cards.len());
    for (at, (name, folder)) in names.into_iter().enumerate() {
        let end = folder.map_or_else(String::new, |folder| {
            // Leave out the end that these folders share. What tells them apart stays.
            let end = common[name].1.unwrap_or(0).max(1);
            match folder.rmatch_indices('/').nth(end - 1) {
                Some((at, _)) if folder[at + 1..].contains('/') => {
                    format!("({}/…)", &folder[..at])
                }
                _ => format!("({folder})"),
            }
        });
        let full = if end.is_empty() {
            name.to_owned()
        } else {
            format!("{name} {end}")
        };
        groups.entry(full).or_default().push(at);
        shown.push((name.to_owned(), end));
    }
    for (name, group) in &groups {
        if group.len() > 1 {
            let numbers = (1..).filter(|n| !groups.contains_key(&format!("{name} {n}")));
            for (&at, numbered) in group.iter().zip(numbers) {
                let end = &mut shown[at].1;
                if !end.is_empty() {
                    end.push(' ');
                }
                end.push_str(&numbered.to_string());
            }
        }
    }
    shown
}

fn index(
    app: &crate::Splat,
    board: &super::Board,
    source: Option<(Revision, Option<u64>)>,
) -> Cards {
    let mut cards: Vec<_> = board.cards().iter().collect();
    cards.sort_by_key(|card| (card.y, card.x));
    let mut rows = Vec::with_capacity(cards.len());
    let names = list_names(app, &cards);
    let choices = ChoiceList::new(cards.into_iter().zip(names).map(|(card, (name, end))| {
        use kit::picker::Detail;
        let kind = super::note::card_type(app, card);
        let row = kit::PickerRow {
            key: card.id.clone(),
            words: name.into(),
            detail: if end.is_empty() {
                kind.clone().map(|words| Detail::Words(words.into()))
            } else {
                Some(Detail::Suffix(end.into(), kind.clone().map(Into::into)))
            },
        };
        let words = format!(
            "{}\n{}\n{}",
            row.title(),
            card.file,
            kind.unwrap_or_default()
        );
        rows.push(row);
        (card.id.clone(), words, None)
    }));
    let mut seen = HashMap::new();
    let mut parallel = HashMap::new();
    for edge in board.edges() {
        let pair = edge.direction();
        let count = seen.entry((pair, &edge.label)).or_insert(0);
        *count += 1;
        if *count > 1 {
            parallel.insert(edge.id.clone(), *count);
        }
    }
    Cards {
        source,
        choices,
        rows,
        parallel,
    }
}

impl super::Tab {
    // History can visit several inactive boards in one refresh. Each board
    // supplies its own names even when two boards use the same card IDs.
    fn indexed(&self, app: &crate::Splat) -> std::rc::Rc<Cards> {
        let generation = app.lookup.index().map(|index| index.generation());
        let source = Some((self.board.revision(), generation));
        let mut kept = self.names.borrow_mut();
        if kept.source != source {
            *kept = std::rc::Rc::new(index(app, &self.board, source));
        }
        kept.clone()
    }

    pub(super) fn arrow_number(&self, app: &crate::Splat, edge: &Edge) -> Option<usize> {
        self.indexed(app).parallel.get(&edge.id).copied()
    }

    fn arrow_heading(&self, app: &crate::Splat, edge: &Edge) -> String {
        let [from, to] = [&edge.from, &edge.to].map(|id| self.card_name(app, id));
        let pair = format!("{from} {} {to}", edge.sign());
        match self.arrow_number(app, edge) {
            Some(n) => format!("Arrow {n} · {pair}"),
            None => pair,
        }
    }

    pub(super) fn arrow_name(&self, app: &crate::Splat, edge: &Edge) -> String {
        let mut name = self.arrow_heading(app, edge);
        if !edge.label.is_empty() {
            name.push_str(&format!(", {}", edge.label));
        }
        name
    }

    pub(super) fn card_name(&self, app: &crate::Splat, id: &str) -> String {
        let cards = self.indexed(app);
        cards
            .choices
            .place(&id.to_owned())
            .map_or_else(|| "Missing card".into(), |at| cards.rows[at].title())
    }
}

pub(super) fn index_cards(root: &mut SplatRoot) {
    if let Some(tab) = root.pages.canvas.tab() {
        root.pages.canvas.cards = tab.indexed(&root.app);
    }
}

/// Read the name from Find a card, including for a card outside the view.
pub(super) fn card_name(root: &SplatRoot, id: &str) -> String {
    let tab = root.pages.canvas.tab().expect("a card on a canvas");
    tab.card_name(&root.app, id)
}

pub(super) fn spoken_name(root: &SplatRoot, card: &Card, window: &Window) -> Option<String> {
    if !window.is_a11y_active() {
        return None;
    }
    Some(card_name(root, &card.id))
}

fn names(root: &SplatRoot) -> Option<(Revision, &ChoiceList<String>)> {
    let names = &root.pages.canvas.name_choices;
    Some((names.revision(), names))
}

/// Even empty tabs need their two insets. Bound the work before measuring words.
fn segments(root: &SplatRoot, limit: Pixels) -> Option<kit::Segmented> {
    let state = &root.pages.canvas;
    let current = state.active.current.as_ref()?;
    let chosen = state.name_choices.place(current).unwrap_or(0);
    (S * 2. * state.names.len() as f32 <= limit)
        .then(|| kit::Segmented::new(TABS, state.names.iter().cloned(), chosen).small())
}

fn tabs(
    root: &mut SplatRoot,
    tabs: Option<kit::Segmented>,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let state = &mut root.pages.canvas;
    let Some(current) = state.active.current.clone() else {
        return div().into_any_element();
    };
    let count = state.names.len();
    let chosen = state.name_choices.place(&current).unwrap_or(0);
    let collapsed = tabs.is_none();
    let revision = state.name_choices.revision();
    let select = kit::on_edit(cx, move |root: &mut SplatRoot, at: &usize| {
        let state = &mut root.pages.canvas;
        if state.name_choices.revision() == revision {
            state.load(state.names[*at].clone());
            if collapsed {
                state.viewport().focus_board();
            }
        }
    });
    if let Some(tabs) = tabs {
        // Also gives the canvas that was open.
        let on_tab = |act: fn(&mut SplatRoot, &str, Option<String>)| {
            kit::on_edit(cx, move |root: &mut SplatRoot, at: &usize| {
                let state = &mut root.pages.canvas;
                if state.name_choices.revision() == revision {
                    let name = state.names[*at].clone();
                    let open = state.active.current.clone();
                    if open.as_ref() != Some(&name) {
                        state.load(name.clone());
                    }
                    if board(root).is_some_and(|board| board.name() == name) {
                        act(root, &name, open);
                    }
                }
            })
        };
        let remove = std::rc::Rc::new(on_tab(|root, _, open| remove_canvas(root, open)));
        let edit = std::rc::Rc::new(on_tab(|root, name, _| rename(root, name)));
        let copy = std::rc::Rc::new(on_tab(|root, name, _| duplicate_canvas(root, name)));
        let ask = on_tab(|root, name, _| rename(root, name));
        let tabs = tabs.on_select(select).on_rename(ask);
        return tabs
            .menus(move |at, _, _| {
                let (edit, copy, remove) = (edit.clone(), copy.clone(), remove.clone());
                vec![
                    kit::MenuItem::new("Rename…")
                        .key("F2")
                        .on_click(move |_, window, cx| edit(&at, window, cx)),
                    kit::MenuItem::new("Duplicate…")
                        .on_click(move |_, window, cx| copy(&at, window, cx)),
                    removal_item().on_click(move |_, window, cx| remove(&at, window, cx)),
                ]
            })
            .into_any_element();
    }
    kit::tabs::menu_row(TABS, count, chosen, select, window, cx);
    let choices = kit::picker::Indexed::new(names);
    kit::Picker::new("canvas-switch", "Choose canvas", choices, cx)
        .chosen(current.clone(), Some(current))
        .focus(state.blank.take_board_focus())
        .one_line()
        .width(width.min(px(280.)))
        .on_pick(|root, pick, _, cx| {
            if let kit::Pick::Row(name) = pick {
                root.pages.canvas.load(name);
                cx.notify();
            }
            kit::Answer::Took
        })
        .into_any_element()
}

fn rename(root: &mut SplatRoot, name: &str) {
    root.pages.canvas.open_form(Field::Rename, name.to_owned());
}

fn duplicate_canvas(root: &mut SplatRoot, name: &str) {
    use splat::content::links;
    let state = &mut root.pages.canvas;
    // Another program can have added a canvas since Splat read the folder.
    let now = state.owner.as_ref();
    let now = now.and_then(|(_, folder)| crate::canvas::list(folder).ok());
    let names = now.as_ref().unwrap_or(&state.names);
    let taken: HashSet<_> = names.iter().map(|name| links::fold(name)).collect();
    let free = crate::encounters::matching_name(&format!("{name} copy"), |name| {
        taken.contains(&links::fold(name))
    });
    state.open_form(Field::Duplicate, free);
}

/// The DM stays on the canvas that was `open`, unless it is the one that goes.
fn remove_canvas(root: &mut SplatRoot, open: Option<String>) {
    let Some(plan) = root.pages.canvas.change(|board| board.deletion()) else {
        return;
    };
    root.delete_note(plan, move |root, plan| {
        let state = &mut root.pages.canvas;
        let removed = state.change(|board| board.remove(plan)).is_some();
        if let Some(open) = open.filter(|name| removed && state.names.contains(name)) {
            state.load(open);
        }
    });
}

fn removal_item() -> kit::MenuItem {
    let item = kit::MenuItem::new("Remove canvas").detail("Text cards go too. World notes stay.");
    item.removal().rule_before()
}

pub(in crate::gui::pages) fn new_canvas(root: &mut SplatRoot) {
    let form = Field::Name(None);
    root.pages.canvas.open_form(form, String::new());
}

fn cancel(id: &'static str, cx: &Context<SplatRoot>) -> kit::Button {
    let button = kit::Button::quiet(id, "Cancel").compact();
    button.on_click(kit::clicked(cx, super::discard_form))
}

fn zoom(scale: f32, cx: &Context<SplatRoot>) -> impl IntoElement {
    use super::viewport::Zoom;
    let click = |act| {
        cx.listener(move |root, _, window, cx| {
            super::viewport::zoom(root, act, None, window);
            cx.notify();
        })
    };
    let less = kit::IconButton::new("canvas-less", icons::SUBTRACT, "Zoom out")
        .hint("Zoom out · Ctrl+−")
        .on_click(click(Zoom::By(0.8)));
    let percent = if scale < 0.01 {
        "<1%".to_owned()
    } else {
        format!("{:.0}%", scale * 100.)
    };
    let actual = kit::Button::quiet("canvas-actual", percent.clone())
        .name(format!("Actual size · {percent}"))
        .compact()
        .reserve_label("100%")
        .hint("Return to 100% · Ctrl+0")
        .on_click(click(Zoom::Actual));
    let more = kit::IconButton::new("canvas-more-zoom", icons::ADD, "Zoom in")
        .hint("Zoom in · Ctrl++")
        .on_click(click(Zoom::By(1.25)));
    let fit = kit::Button::quiet("canvas-fit", "Fit")
        .compact()
        .hint("Fit the canvas · Shift+1")
        .on_click(click(Zoom::Fit));
    kit::h_flex()
        .flex_none()
        .child(less)
        .child(actual)
        .child(more)
        .child(fit)
}

fn submit(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    crate::gui::pages::world::protect(root);
    *root.pages.canvas.form_error() = None;
    match root.pages.canvas.submit(&mut root.app) {
        Ok(Some(note)) => super::from_world(root, &note, window),
        Ok(None) => {}
        Err(why) => *root.pages.canvas.form_error() = Some(why),
    }
    cx.notify();
}

fn form(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let form = root.pages.canvas.form_mut()?;
    let (field, words, focus) = (
        form.field.clone(),
        form.words.clone(),
        std::mem::take(&mut form.focus),
    );
    // Words that the DM typed stay when the keyboard comes back.
    let select = focus && !form.unfinished();
    let replacement = match (&field, &form.was) {
        (Field::Group(_), SavedWords::Changed(now)) => Some(("Replace name", "name", now)),
        (Field::Arrow { .. }, SavedWords::Changed(now)) => Some(("Replace label", "label", now)),
        _ => None,
    }
    .map(|(replace, what, now)| (replace, format!("The {what} changed to “{now}”.")));
    let (heading, commit) = match &field {
        Field::Name(None) => ("New canvas".to_owned(), "Create canvas"),
        Field::Name(Some(note)) => (format!("New canvas for {}", note.name), "Create canvas"),
        Field::Rename => (format!("Rename {}", board(root)?.name()), "Rename"),
        Field::Duplicate => (format!("Duplicate {}", board(root)?.name()), "Duplicate"),
        Field::MakeNote { .. } => ("World note name".to_owned(), "Make note"),
        Field::Group(_) => ("Group name".to_owned(), "Save name"),
        Field::Arrow { ends, edge } => {
            let tab = root.pages.canvas.tab()?;
            // Another program can turn the arrow around while the form is open.
            let heading = match edge.id().and_then(|id| ends.edge(&tab.board, id)) {
                Some(saved) => tab.arrow_heading(&root.app, saved),
                None => {
                    let [from, to] = [&ends.from, &ends.to].map(|id| card_name(root, id));
                    format!("{from} → {to}")
                }
            };
            (
                heading,
                if edge.id().is_some() {
                    "Save label"
                } else {
                    "Add arrow"
                },
            )
        }
    };
    let label = match field {
        Field::Arrow { .. } => "Arrow label (optional)",
        Field::MakeNote { .. } => "World note name",
        Field::Group(_) => "Group name",
        _ => "Canvas name",
    };
    let side = match field {
        Field::Arrow {
            edge: super::Arrow::New(side),
            ..
        } => {
            let name = |side: Option<Side>| side.map_or("Automatic", side_name);
            let pick = kit::Dropdown::keyed(
                "canvas-start-side",
                "Start side",
                SIDES.map(|side| (side, name(side))),
                Some(side),
            )
            .trigger_label(side, format!("Start side · {}", name(side)));
            Some(pick.density(Density::Read).on_select(kit::on_edit(
                cx,
                |root: &mut SplatRoot, side| {
                    if let Some(form) = root.pages.canvas.form_mut()
                        && let Field::Arrow {
                            edge: super::Arrow::New(start),
                            ..
                        } = &mut form.field
                    {
                        *start = *side;
                    }
                },
            )))
        }
        _ => None,
    };
    let (ok, warning) = match replacement {
        Some((replace, why)) => (
            kit::Button::destructive("canvas-submit", replace),
            Some(gpui::SharedString::from(why)),
        ),
        None => (kit::Button::primary("canvas-submit", commit), None),
    };
    let input = kit::TextField::new("canvas-input", words)
        .name(label)
        .placeholder(label)
        .warning(warning.clone())
        .focus(focus)
        .focus_selected(select)
        .on_change(kit::on_edit(cx, |root: &mut SplatRoot, words: &str| {
            let state = &mut root.pages.canvas;
            if let Some(form) = state.form_mut() {
                words.clone_into(&mut form.words);
                *state.form_error() = None;
            }
        }))
        .on_enter(kit::on_window_act(cx, submit));
    let back = cancel("canvas-cancel", cx);
    let ok = ok
        .compact()
        .on_click(cx.listener(|root, _, window, cx| submit(root, window, cx)));
    let form = kit::pane_step::form(Default::default(), kit::on_act(cx, super::cancel))
        .gap(XS)
        .flex_none();
    let form = if let Mode::Form(name) = &root.pages.canvas.mode {
        let error = name.name_error.clone().map(Into::into);
        let input = div().w_full().max_w(px(240.)).child(input);
        form.max_w(FORM_WIDTH)
            .child(kit::field(heading, None, error, input).pb_0())
    } else {
        form.child(kit::secondary_text(heading).truncate())
            .child(input)
            .children(side)
    };
    let warning = warning.map(|why| kit::Message::new(kit::Tone::Warning, why).small());
    let form = form
        .children(warning)
        .child(kit::button::inline_form_actions(back, ok).flex_none());
    Some(form.into_any_element())
}

pub(super) fn arrow_form(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<(AnyElement, String, String)> {
    let (ends, _) = root.pages.canvas.form_mut()?.field.arrow()?;
    let (from, to) = (ends.from.clone(), ends.to.clone());
    Some((form(root, cx)?, from, to))
}

fn removal(root: &SplatRoot, id: &str) -> Option<String> {
    let chosen = super::selection(root).filter(|s| s.contains(id))?;
    match &chosen.mode {
        super::Selected::Cards(ids) if !ids.is_empty() => {
            Some(format!("Remove {} cards", ids.len() + 1))
        }
        _ => None,
    }
}

pub(super) fn remove(root: &mut SplatRoot, id: &str, revision: Revision) {
    if super::at_revision(root, revision) && root.pages.canvas.settle_text() {
        let ids = super::group(root, id);
        take_away(root, id, ids, ("Removed", "remove"));
    }
}

fn take_away(root: &mut SplatRoot, id: &str, ids: HashSet<String>, (did, verb): (&str, &str)) {
    let group = board(root)
        .and_then(|board| board.card(id))
        .is_some_and(Card::is_group);
    let name = match ids.len() {
        1 => format!("“{}”", card_name(root, id)),
        n if group => format!(
            "“{}” and {} in it",
            card_name(root, id),
            crate::design::count(n - 1, "card", "cards")
        ),
        n => format!("{n} cards"),
    };
    let state = &mut root.pages.canvas;
    let removed = state.change(|board| {
        let count = board.remove_cards(&ids)?;
        if let Some(wrote) = &mut board.wrote {
            let object = match count {
                0 => name,
                n => format!("{name} and {}", crate::design::count(n, "arrow", "arrows")),
            };
            wrote.words = format!("{did} {object}.");
            wrote.undo = format!("Undo {verb} {object}");
        }
        Ok(())
    });
    if removed.is_some() {
        state.select(None);
    }
}

/// The selected cards, or a group with the cards that move with it.
fn taken(board: &super::Board, tab: &super::Tab, id: &str) -> HashSet<String> {
    let Some(group) = board.card(id).filter(|card| card.is_group()) else {
        return tab.with_selected(id);
    };
    let held = board.cards().iter().filter(|card| group.holds(card));
    held.map(|card| card.id.clone())
        .chain([id.to_owned()])
        .collect()
}

/// The words of the cards from top to bottom, for a text field or another app.
fn words(root: &SplatRoot, clip: &Clip) -> String {
    let mut cards: Vec<_> = clip.cards().iter().collect();
    cards.sort_by_key(|card| (card.y, card.x));
    let words = cards.into_iter().map(|card| match &card.content {
        Content::Text(text) => text.clone(),
        _ => super::card_title(&root.app, card),
    });
    let words: Vec<_> = words.filter(|words| !words.trim().is_empty()).collect();
    words.join("\n\n")
}

/// Put the words of the cards on the clipboard, with their JSON Canvas text beside them for a canvas.
/// A cut then removes the cards.
pub(super) fn copy_cards(root: &mut SplatRoot, id: &str, cut: bool, cx: &mut gpui::App) {
    // The clipboard gets the words that the DM sees, also those of an open card.
    if !root.pages.canvas.settle_text() {
        return;
    }
    let Some(tab) = root.pages.canvas.tab() else {
        return;
    };
    let ids = taken(&tab.board, tab, id);
    let clip = tab.board.clip(&ids);
    let cards = match clip.text() {
        Ok(cards) => cards,
        Err(why) => return super::error(root, why),
    };
    let words = words(root, &clip);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string_with_metadata(words, cards));
    root.pages.canvas.copied = None;
    if cut {
        take_away(root, id, ids, ("Cut", "cut"));
    }
}

/// Add the cards of the clipboard at this place, if they cover no card there, or else in free space.
pub(super) fn paste_cards(root: &mut SplatRoot, clip: &Clip, at: Option<(i32, i32)>) {
    let state = &mut root.pages.canvas;
    // A paste that an outside change stops must not move the view.
    state.refresh(true);
    if state.read_error.is_some() {
        return;
    }
    let Some(tab) = state.tab_mut() else { return };
    let paste = tab.board.plan_paste(clip);
    let here = &paste.here;
    let names: Vec<_> = here.values().map(|id| title(root, id)).collect();
    let names = match &names[..] {
        [] => None,
        [name] => Some(format!("{name} is already on this canvas.")),
        names => Some(format!("{} notes are already on this canvas.", names.len())),
    };
    let added = paste.added();
    let state = &mut root.pages.canvas;
    let Some(around) = Frame::around(added.clone().map(Card::frame)) else {
        // Their arrows can be missing.
        let arrows = state.change(|board| {
            board.paste_planned(&paste, (0, 0), ("Pasted", "paste"))?;
            Ok(board.wrote.is_some())
        });
        let Some(arrows) = arrows else { return };
        // Prefer a visible title, breaking ties in clipboard order. Focus and
        // reveal the selection itself, including when no arrow needed a write.
        let order: HashMap<_, _> = clip
            .cards()
            .iter()
            .enumerate()
            .filter_map(|(at, card)| Some((here.get(&card.id)?.as_str(), std::cmp::Reverse(at))))
            .collect();
        state.mark_by(here.values().cloned().collect(), |id| order[id]);
        if let Some(lead) = state
            .tab()
            .and_then(super::Tab::selected)
            .map(str::to_owned)
        {
            state.viewport().return_to(&lead);
        }
        if !arrows {
            state.error = names;
        }
        return;
    };
    let tab = state.tab_mut().expect("the canvas of the paste");
    let at = at.filter(|&(x, y)| {
        let place = Frame { x, y, ..around };
        let mut cards = tab.board.cards().iter().filter(|card| !card.is_group());
        !cards.any(|card| place.meets(card.frame()))
    });
    let size = (around.width, around.height);
    let at = at.unwrap_or_else(|| tab.suggest(size, Default::default()).at);
    let by = (at.0.saturating_sub(around.x), at.1.saturating_sub(around.y));
    let lead = added
        .clone()
        .find(|card| !card.is_group())
        .or(added.clone().next());
    let lead = lead.map(|card| card.id.clone());
    let copies = state.change(|board| {
        let copies = board.paste_planned(&paste, by, ("Pasted", "paste"))?;
        if let (Some(wrote), Some(names)) = (&mut board.wrote, &names) {
            wrote.words = format!("{} {names}", wrote.words);
        }
        Ok(copies)
    });
    if let (Some(copies), Some(lead)) = (copies, lead) {
        choose_copies(root, &copies, &lead);
    }
}

/// Select the new cards. The copy of `lead` has the keyboard.
pub(super) fn choose_copies(root: &mut SplatRoot, copies: &HashMap<String, String>, lead: &str) {
    let state = &mut root.pages.canvas;
    let copy = &copies[lead];
    state.mark(copies.values().cloned().collect(), Some(copy));
    state.viewport().resume(copy);
    state.viewport().added(copy);
}

/// The menu actions that put these cards on the clipboard.
pub(super) fn clip_items(
    id: &str,
    what: &str,
    revision: Revision,
    cx: &Context<SplatRoot>,
) -> [kit::MenuItem; 2] {
    [("Copy", "Ctrl+C", false), ("Cut", "Ctrl+X", true)].map(|(verb, key, cut)| {
        let id = id.to_owned();
        let click = cx.listener(move |root, _, _, cx| {
            if super::at_revision(root, revision) {
                copy_cards(root, &id, cut, cx);
            }
            cx.notify();
        });
        kit::MenuItem::new(format!("{verb} {what}"))
            .key(key)
            .on_click(click)
    })
}

/// Put the selected cards in a new group.
fn group(root: &mut SplatRoot, id: &str, revision: Revision) {
    if !super::at_revision(root, revision) {
        return;
    }
    let ids = super::group(root, id);
    add_group(root, |board| board.group(&ids));
}

/// Add a group, and ask for its name.
pub(super) fn add_group(
    root: &mut SplatRoot,
    add: impl FnOnce(&mut crate::canvas::Board) -> Result<String, String>,
) {
    let state = &mut root.pages.canvas;
    if let Some(group) = state.change(add) {
        state.open_group(&group);
        // Its name stands above the cards, where the view can end.
        state.viewport().show(&group);
    }
}

#[derive(Clone, Copy)]
enum CopyNote {
    Words,
    File,
    Link,
}

fn copy(
    what: CopyNote,
    root: &SplatRoot,
    owner: &Subject,
    window: &mut Window,
    cx: &mut gpui::App,
) -> Result<kit::Copied<Subject>, String> {
    let changed = "The note changed. Open its menu again.";
    let (campaign, index) = super::super::world::world(root).ok_or(changed)?;
    let at = super::resolved(root, &owner.card).ok_or(changed)?;
    let item = &index.items[at];
    if Subject::new(root, &owner.card, &campaign, item) != *owner {
        return Err(changed.into());
    }
    let text = match what {
        CopyNote::File => {
            let path = campaign.path.join(owner.file.path());
            return kit::Copied::file(owner.clone(), path, window, cx);
        }
        CopyNote::Words => {
            let texts = &root.app.world_notes;
            let held = texts.held_view(&campaign, &owner.file);
            super::note::card_words(item, held.as_ref()).to_owned()
        }
        CopyNote::Link => {
            let context = splat_note_editor::LinkContext::Prose;
            let link = crate::gui::links::written_link(&index, at, None, context)?;
            link.text().to_owned()
        }
    };
    Ok(kit::Copied::write(owner.clone(), text, window, cx))
}

pub(super) fn card_menu(
    root: &SplatRoot,
    menu: gpui::ElementId,
    card: &Card,
    revision: Revision,
    actions: Vec<kit::MenuItem>,
    links: impl Iterator<Item = kit::MenuItem>,
    cx: &Context<SplatRoot>,
) -> kit::LayerMenu {
    let mut layer = kit::LayerMenu::new(menu);
    for action in actions {
        layer = layer.item(action);
    }
    let id = &card.id;
    let several = removal(root, id);
    let owner = Subject::current(root, id);
    let copies_note = card.note() && several.is_none();
    if copies_note {
        for (what, label, icon) in [
            (CopyNote::Words, "Copy note", icons::COPY),
            (CopyNote::File, "Copy note file", icons::DOCUMENT),
            (CopyNote::Link, "Copy note link", icons::LINK),
        ] {
            let item = kit::MenuItem::new(label).icon(icon);
            let item = if matches!(what, CopyNote::Words) {
                item.rule_before()
            } else {
                item
            };
            layer = layer.item(match owner.clone() {
                Some(owner) => item.on_click(cx.listener(move |root, _, window, cx| {
                    match copy(what, root, &owner, window, cx) {
                        Ok(receipt) => root.pages.canvas.copied = Some(receipt),
                        Err(why) => super::error(root, why),
                    }
                    cx.notify();
                })),
                None => {
                    let why = "Reconnect the note first.";
                    let item = item.held(true).accessible_name(format!("{label}. {why}"));
                    match what {
                        CopyNote::Words => item.heading_before(why),
                        _ => item,
                    }
                }
            });
        }
    }
    let what = if several.is_some() { "cards" } else { "card" };
    let [copy, cut] = clip_items(id, what, revision, cx);
    let copy = match copies_note {
        true => copy,
        false => copy.rule_before(),
    };
    layer = layer.item(copy).item(cut);
    for link in links {
        layer = layer.item(link);
    }
    if several.is_some() {
        let id = id.to_owned();
        let click = kit::clicked(cx, move |root| group(root, &id, revision));
        layer = layer.item(kit::MenuItem::new("Group").on_click(click));
    }
    let label = several.unwrap_or_else(|| REMOVE.to_owned());
    let id = id.to_owned();
    let click = kit::clicked(cx, move |root| remove(root, &id, revision));
    layer.item(
        kit::MenuItem::new(label)
            .key("Delete")
            .removal()
            .rule_before()
            .on_click(click),
    )
}

pub(super) fn duplicate(root: &mut SplatRoot, id: &str, revision: Revision) {
    if !super::at_revision(root, revision) {
        return;
    }
    // A copy that an outside change stops must not move the view.
    root.pages.canvas.refresh(true);
    if !super::at_revision(root, revision) {
        return super::error(
            root,
            "The canvas changed on disk. Duplicate the card again.".into(),
        );
    }
    let state = &mut root.pages.canvas;
    let Some(tab) = state.tab_mut() else { return };
    let ids = tab.with_selected(id);
    // Refuse before the view moves to the place of the copy.
    if let Some(why) = tab.board.duplicate_blocked(&ids) {
        return super::error(root, why.into());
    }
    let cards = ids.iter().filter_map(|id| tab.board.card(id));
    let Some(around) = Frame::around(cards.map(Card::frame)) else {
        return;
    };
    let site = tab.suggest((around.width, around.height), Default::default());
    let by = (
        site.at.0.saturating_sub(around.x),
        site.at.1.saturating_sub(around.y),
    );
    if let Some(copies) = state.change(|board| board.duplicate(&ids, by)) {
        choose_copies(root, &copies, id);
    }
}

fn arrow_blocked(board: &super::Board) -> Option<&'static str> {
    (board.cards().len() < 2).then_some("Add a second card first.")
}

/// The bar and card menu offer the same command on the same board revision.
pub(super) fn arrow_button(board: &super::Board, id: &str, cx: &Context<SplatRoot>) -> kit::Button {
    let revision = board.revision();
    let from = id.to_owned();
    let draw = cx.listener(move |root, event: &gpui::ClickEvent, window, cx| {
        if super::at_revision(root, revision) {
            let keyboard = matches!(event, gpui::ClickEvent::Keyboard(_));
            draw_arrow(root, &from, keyboard, window, cx);
            cx.notify();
        }
    });
    kit::Button::quiet("canvas-arrow", "Draw arrow")
        .reserve_label("Cancel")
        .blocked(arrow_blocked(board))
        .on_click(draw)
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
    if tab.board.card(id).is_none_or(Card::is_group) {
        return;
    }
    if let Some(why) = arrow_blocked(&tab.board) {
        state.error = Some(why.into());
        return;
    }
    tab.selection = Some(super::Selection::new(id.to_owned()));
    state.reset();
    state.mode = Mode::Target;
    state.viewport().resume(id);
    if keyboard {
        kit::picker::open(CARDS, window, cx);
    }
}

pub(super) fn lists_cards(window: &Window, cx: &gpui::App) -> bool {
    kit::menu::is_open(&CARDS.into(), window, cx)
}

/// All cards. An arrow that waits for its target has the list in the bar at its card.
pub(super) fn card_picker(
    root: &SplatRoot,
    picking: bool,
    cx: &Context<SplatRoot>,
) -> impl IntoElement + use<> {
    let mut choices = kit::picker::Indexed::new(|root: &SplatRoot| {
        let cards = &root.pages.canvas.cards;
        Some((cards.source?, &cards.choices))
    })
    .row_at(|root, at| root.pages.canvas.cards.rows[at].clone());
    let tab = root.pages.canvas.tab().expect("a picker on a canvas");
    let moving = tab.view.move_picker;
    let mut heading = None;
    let (key, label, value) =
        if let Some((other, words)) = moving.and_then(|m| m.choices(&tab.board)) {
            choices = choices.excluding(other.to_owned());
            heading = Some(words);
            (MOVE, "Move arrow", "Move arrow")
        } else if picking {
            if let Some(id) = selected(root) {
                choices = choices.excluding(id.to_owned());
            }
            (CARDS, "Choose target", "Target")
        } else {
            (CARDS, "Find a card", "Find a card")
        };
    let mut picker = kit::Picker::new(key, label, choices, cx)
        .one_line()
        .search_name("Find by name, type or file")
        .chosen(value, None)
        .density(Density::Read)
        .width(CARDS_WIDTH);
    if let Some(heading) = heading {
        picker = picker.search_heading(heading);
    }
    picker.on_pick(move |root, pick, _, cx| {
        if let kit::Pick::Row(id) = pick {
            match moving {
                Some(moving) => moving.apply(root, &id),
                None => super::jump(root, None, &id),
            }
            cx.notify();
        }
        kit::Answer::Took
    })
}

/// Only the current step of this canvas can move out of the footer.
/// An edited note loses its creation result, leaving the placement Undo.
pub(super) fn compact(root: &SplatRoot) -> Option<(crate::design::ResultOrder, Option<String>)> {
    let state = &root.pages.canvas;
    let tab = state.tab()?;
    let &(id, ref display) = tab.compact.as_ref()?;
    let acts = &state.active.acts;
    let act = if matches!(display, super::Compact::Discard(_)) {
        // Outside the toolbar the draft stays in Recent actions, without a new message.
        if state.text_edited()
            || matches!(state.mode, Mode::Form(_) | Mode::Destination { .. })
            || acts.changed_since(&tab.key(), id)
        {
            return None;
        }
        acts.newest_first().find(|act| act.id == id)?
    } else {
        if tab.acted != Some(tab.board.revision()) {
            return None;
        }
        acts.of(tab.key())?
    };
    if act.id != id || act.refused.is_some() {
        return None;
    }
    match display {
        // A move exchanges the whole file. Wait for the text visit to end.
        super::Compact::Move if state.text_edited() => Some((id, None)),
        super::Compact::Move | super::Compact::Discard(_) => Some((id, Some(act.undo.clone()?))),
        super::Compact::Created(card, creation) => {
            // The placement already knows the card while World is indexing its new file.
            let files = &root.app.world_page.files;
            (card == selected(root)?
                && files
                    .acts
                    .newest_first()
                    .any(|act| act.id == *creation && !act.dismissed && act.refused.is_none()))
            .then_some((id, None))
        }
    }
}

fn card_controls(root: &mut SplatRoot, tight: bool, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let picking = super::connect_mode(root);
    let searching = matches!(root.pages.canvas.mode, Mode::Search(..));
    let add = if searching {
        kit::Button::quiet("canvas-cancel", "Cancel")
            .reserve_label("Add note")
            .on_click(kit::clicked(cx, super::cancel))
    } else {
        kit::Button::quiet("canvas-add", "Add note")
            .reserve_label("Cancel")
            .hint("Double-click empty space to choose where the card goes.")
            .on_click(kit::clicked(cx, super::add_note))
    };
    let add = if tight {
        add
    } else {
        add.icon(if searching { icons::CLOSE } else { icons::ADD })
    };
    let mut row = kit::wrapping_row().gap_x(S).gap_y(XS).flex_none();
    row = row.child(add.compact());
    let tab = root.pages.canvas.tab();
    if tab.is_none_or(|tab| tab.board.cards().is_empty()) {
        return row;
    }
    row.children((!picking).then(|| card_picker(root, false, cx)))
}

fn toolbar_undo(root: &SplatRoot, narrow: bool, cx: &Context<SplatRoot>) -> Option<kit::Button> {
    let (id, Some(label)) = compact(root)? else {
        return None;
    };
    let button = kit::Button::quiet("canvas-toolbar-undo", if narrow { "" } else { "Undo" })
        .compact()
        .name(label.clone())
        .hint(label);
    let press = kit::on_act(cx, move |root: &mut SplatRoot| {
        if (super::guard().allow)(root) {
            crate::design::acts::undo(root, |r| &mut r.pages.canvas.active.acts, id);
        }
    });
    Some(kit::undo_button(button, press))
}

pub(super) fn card_actions(
    root: &SplatRoot,
    id: &str,
    width: Pixels,
    cx: &Context<SplatRoot>,
) -> (Option<gpui::Div>, Vec<kit::Button>) {
    let picking = super::connect_mode(root);
    let tab = root.pages.canvas.tab().unwrap();
    let id = id.to_owned();
    let mut actions = Vec::new();
    if let Some(label) = removal(root, &id) {
        let revision = tab.board.revision();
        let of = id.clone();
        let click = kit::once(kit::clicked(cx, move |root| group(root, &of, revision)));
        let make = kit::Button::quiet("canvas-group", "Group")
            .compact()
            .hint("Put the selected cards in a new group.");
        let make = make.density(Density::Read).on_click(click);
        let click = kit::clicked(cx, move |root| remove(root, &id, revision));
        let button = kit::Button::quiet("canvas-remove", label)
            .compact()
            .hint("Keep the notes. Remove the selected cards and their arrows.");
        let remove = button.density(Density::Read).on_click(click);
        return (None, vec![make, remove]);
    }
    let name = card_name(root, &id);
    let reveal = tab
        .board
        .card(&id)
        .filter(|card| !tab.view.title_visible(card))
        .map(|_| {
            let shown = id.clone();
            let hint = format!("Show selected card · {name}");
            kit::IconButton::new("canvas-reveal-source", icons::ARMED, hint.clone())
                .hint(hint)
                .on_click(kit::clicked(cx, move |root| {
                    root.pages.canvas.viewport().return_to(&shown);
                }))
        });
    let slot = reveal.map(|button| div().w(kit::IconButton::SIZE).flex_none().child(button));
    let arrow = if picking {
        kit::Button::quiet("canvas-arrow-cancel", "Cancel")
            .reserve_label("Draw arrow")
            .hint(format!("Cancel the arrow from {name}"))
            .on_click(kit::clicked(cx, super::cancel))
    } else {
        arrow_button(&tab.board, &id, cx)
    };
    actions.push(arrow.density(Density::Read));
    let revision = tab.board.revision();
    let hint = format!("Remove {name} and its arrows.");
    let click = kit::clicked(cx, move |root| remove(root, &id, revision));
    let remove = if width < px(340.) {
        kit::IconButton::new("canvas-remove", icons::REMOVE, REMOVE)
    } else {
        kit::Button::quiet("canvas-remove", REMOVE).density(Density::Read)
    };
    actions.push(remove.hint(hint).on_click(click));
    (slot, actions)
}

fn destination(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    const PICKER: &str = "canvas-destination";
    let Mode::Destination { note, focus } = &mut root.pages.canvas.mode else {
        return None;
    };
    if std::mem::take(focus) {
        kit::picker::open(PICKER, window, cx);
    }
    let words = format!("Add {} to", note.name);
    let choices = kit::picker::Indexed::new(names);
    let picker = kit::Picker::new(PICKER, "Choose canvas", choices, cx)
        .chosen("Choose canvas", root.pages.canvas.active.current.clone())
        .search_name("Find a canvas")
        .clear("New canvas…")
        .width(FORM_WIDTH.min(width))
        .on_pick(|root, pick, window, cx| {
            let state = &mut root.pages.canvas;
            let Mode::Destination { note, .. } = &state.mode else {
                return kit::Answer::Took;
            };
            let note = note.clone();
            match pick {
                kit::Pick::Row(name) => {
                    state.load(name);
                    if state.read_error.is_none() {
                        super::from_world(root, &note, window);
                    }
                }
                kit::Pick::Clear => state.open_form(Field::Name(Some(note)), String::new()),
                kit::Pick::Create(_) => {}
            }
            cx.notify();
            kit::Answer::Took
        });
    let cancel = cancel("canvas-destination-cancel", cx);
    let row = kit::wrapping_row().gap(S);
    let row = row.child(kit::secondary_text(words).truncate());
    Some(row.child(picker).child(cancel).into_any_element())
}

pub(super) fn render(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if let Some(destination) = destination(root, width, window, cx) {
        return destination;
    }
    if matches!(root.pages.canvas.mode, Mode::Form(_))
        && let Some(form) = form(root, cx)
    {
        return form;
    }
    let mut head = kit::h_flex().gap(XS).flex_none();
    let icon = Density::Read.control();
    let narrow = width < px(320.);
    // Reserve the same room for Undo while dragging so the board never moves.
    let together = width >= px(610.);
    // Leave the tabs and the board in place when the keyboard changes hands.
    let populated = board(root).is_some_and(|board| !board.cards().is_empty());
    let line = if together { px(610.) } else { px(320.) };
    let full = "Type to add a text card";
    let short = "Type for a card";
    let buttons = icon * 2. + S * 2.;
    let segments = segments(root, width - buttons);
    let needed = segments.as_ref().map(|tabs| tabs.width(window));
    let reserve = |words| kit::measure::width(window, Type::Small, words) + S;
    let space_for = |tight| {
        let cue = if populated {
            reserve(if tight { short } else { full })
        } else {
            px(0.)
        };
        if narrow {
            width
        } else if together {
            // In a tight row, omit the icon on Add note and use the Undo icon alone.
            let saved = if tight {
                ICON_SLOT + kit::measure::width(window, Type::Body, "Undo")
            } else {
                px(0.)
            };
            width - px(464.) - cue + saved
        } else {
            width - px(164.)
        }
    };
    // Keep direct access to the open canvases before spending room on longer labels.
    let tight = populated
        && (width < line + reserve(full)
            || needed.is_some_and(|tabs| {
                tabs + buttons > space_for(false) && tabs + buttons <= space_for(true)
            }));
    let space = space_for(tight);
    let words = if tight { short } else { full };
    let cue = (populated && super::viewport::takes_text(root, window, cx))
        .then(|| kit::secondary_text(words).flex_none());
    let new = kit::Button::quiet("canvas-new", "New canvas")
        .icon(icons::ADD)
        .compact()
        .on_click(kit::clicked(cx, new_canvas));
    head = if root.pages.canvas.empty_page() {
        let first = kit::Button::secondary("canvas-new", "New canvas").opens_form();
        head.child(
            first
                .icon(icons::ADD)
                .on_click(kit::clicked(cx, new_canvas)),
        )
    } else if root.pages.canvas.names.is_empty() {
        head.child(new.flush())
    } else {
        let tabs_fit = needed.is_some_and(|width| width + buttons <= space);
        let room = space - new.width(window) - icon - S * 2.;
        let segments = segments.filter(|_| tabs_fit);
        if space < px(288.) || (tabs_fit && needed.is_some_and(|width| width > room)) {
            let new = kit::IconButton::new("canvas-new", icons::ADD, "New canvas");
            head.child(tabs(
                root,
                segments,
                (space - buttons).max(px(64.)),
                window,
                cx,
            ))
            .child(new.on_click(kit::clicked(cx, new_canvas)))
        } else {
            head.child(tabs(root, segments, room.max(px(80.)), window, cx))
                .child(new)
        }
    };
    let reload = kit::clicked(cx, |root: &mut SplatRoot| root.pages.canvas.reload());
    let Some(board) = board(root) else {
        if root.pages.canvas.empty_page() {
            let first = kit::empty_state(
                icons::LINK,
                "Connect your notes on a canvas",
                "Map a faction’s allies or plan the scenes for your next session.",
                Some(head),
            );
            return kit::v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(first)
                .into_any_element();
        }
        let reload = kit::IconButton::new("canvas-reload", icons::REFRESH, "Reload canvases")
            .on_click(reload);
        return head.child(reload).into_any_element();
    };
    let (name, revision) = (board.name().to_owned(), board.revision());
    let menu = kit::MenuButton::more("canvas-actions", "canvas-more", &name);
    let source = name.clone();
    let copy = kit::clicked(cx, move |root: &mut SplatRoot| {
        duplicate_canvas(root, &source)
    });
    let rename = kit::clicked(cx, move |root: &mut SplatRoot| rename(root, &name));
    let remove = kit::clicked(cx, move |root: &mut SplatRoot| {
        if super::at_revision(root, revision) {
            remove_canvas(root, None);
        }
    });
    let menu = menu
        .item(kit::MenuItem::new("Rename canvas…").on_click(rename))
        .item(kit::MenuItem::new("Duplicate canvas…").on_click(copy))
        .item(kit::MenuItem::new("Reload canvases").on_click(reload))
        .item(removal_item().on_click(remove));
    let moving = kit::menu::is_open(&MOVE.into(), window, cx);
    if !moving {
        root.pages.canvas.viewport().move_picker = None;
    } else if let Some(tab) = root.pages.canvas.tab()
        && tab.view.move_picker.is_some_and(|m| !m.current(&tab.board))
    {
        let name = tab.board.name();
        let reason = format!("{name}.canvas changed. Move the arrow again.");
        root.pages.canvas.viewport().move_picker = None;
        super::error(root, reason);
        kit::menu::close_open_popup(window, cx);
    }
    if moving || lists_cards(window, cx) {
        index_cards(root);
    }
    let cards = card_controls(root, tight, cx);
    let undo = toolbar_undo(root, narrow || tight, cx);
    let scale = root.pages.canvas.viewport().scale();
    let controls = kit::v_flex().gap(XS).flex_none();
    let head = head.child(menu);
    if together {
        controls.child(
            head.child(cards.children(undo).children(cue))
                .child(div().flex_1())
                .child(zoom(scale, cx)),
        )
    } else if narrow {
        let row = kit::h_flex().gap(S).child(zoom(scale, cx)).children(cue);
        controls.child(head).child(row).child(cards.children(undo))
    } else {
        controls
            .child(head.child(div().flex_1()).child(zoom(scale, cx)))
            .child(cards.children(undo).children(cue))
    }
    .into_any_element()
}

pub(super) fn footer(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    let state = &root.pages.canvas;
    let template = state.tab().filter(|_| state.adding()).and_then(|tab| {
        tab.search
            .refusal
            .as_ref()
            .map(|error| error.message().to_owned())
    });
    let label = state.label_fault();
    let read = state
        .read_error
        .as_ref()
        .filter(|_| state.draft_read_error().is_none());
    let faults = [
        read,
        label.as_ref(),
        state.error.as_ref(),
        template.as_ref(),
    ];
    let faults = faults.into_iter().flatten();
    let faults = faults.map(|why| (kit::Tone::Error, why.clone()));
    let warning = state.tab().and_then(|tab| tab.board.warning());
    let warning = warning.map(|words| (kit::Tone::Warning, words.to_owned()));
    let line = |(tone, words)| kit::Message::new(tone, words).small().into_any_element();
    let mut lines: Vec<_> = faults.chain(warning).map(line).collect();
    if let Some(button) = super::text::resume(state, cx) {
        lines.push(button);
    }
    if matches!(state.mode, Mode::Browse)
        && state
            .tab()
            .is_some_and(|tab| tab.unfinished_labels().next_back().is_some())
    {
        let resume = kit::Button::quiet("resume-label", "Resume label")
            .compact()
            .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
                root.pages.canvas.resume_label(None);
            }));
        lines.push(
            kit::wrapping_row()
                .gap(XS)
                .child(kit::secondary_text("Label kept on this canvas."))
                .child(resume)
                .into_any_element(),
        );
    }
    let hidden = compact(root).map(|(id, _)| id);
    let acts = state
        .active
        .acts
        .shown(state.shown_owners())
        .filter(|act| Some(act.id) != hidden);
    lines.extend(kit::acts::guarded(
        "canvas-acts",
        acts,
        cx,
        |root| root,
        |root| &mut root.pages.canvas.active.acts,
        super::guard(),
    ));
    if let Some(id) = selected(root).map(str::to_owned) {
        lines.extend(properties::result(root, &id, cx));
        let note = root
            .app
            .lookup
            .index()
            .and_then(|index| Some(index.items[super::resolved(root, &id)?].entry.id));
        let host = crate::gui::pages::world::reader::Host::World;
        lines.extend(crate::gui::pages::world::note_acts(root, host, note, cx));
    }
    lines
}
