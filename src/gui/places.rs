//! The window's Back and Forward, and the place of the keyboard in each visit.
use crate::Page;
use crate::gui::{SplatRoot, Surface, kit, pages};
use crate::history::Step;
use crate::places::Place;
use gpui::prelude::*;
use gpui::{ClickEvent, Context, MouseButton, NavigationDirection, Window, actions};

/// A place of the history, as the owner of the keyboard in it.
#[derive(Clone)]
struct Visit(Place);

impl PartialEq for Visit {
    fn eq(&self, other: &Self) -> bool {
        self.0.is(&other.0)
    }
}

/// Where the keyboard was in a visit.
enum At {
    /// In the text that the page makes anew each time it opens the place: see `focus_text`.
    Text,
    Control(kit::pane_step::Origin),
    /// On a control of the canvas beside a session.
    Canvas(kit::pane_step::Origin),
    /// In the left editor of a session's note.
    LeftNote,
}

#[derive(Default)]
pub(super) struct Keyboard {
    last: Option<Visit>,
    /// A button that acts opens the page: see `sessions::note::State::act_first`.
    by_act: bool,
    recent: Vec<(Visit, At)>,
}

impl Keyboard {
    /// The DM asked for the page, also when it shows already.
    pub(super) fn opens_again(&mut self) {
        self.last = None;
    }

    pub(super) fn opens_by_act(&mut self) {
        self.opens_again();
        self.by_act = true;
    }
}

fn text_has_keyboard(root: &SplatRoot, window: &Window, cx: &Context<SplatRoot>) -> bool {
    match root.app.page {
        Page::World => root.pages.world.jump.writing(window, cx).is_some(),
        Page::Sessions if root.app.sessions.gv_templates_shown() => {
            // The name of a new template is a field, and not the text.
            root.app.sessions.gv_new_template_name().is_none() && kit::field::typing(window)
        }
        Page::Sessions => {
            let note = pages::sessions::note::page_editor(root);
            note.is_some_and(|note| note.focused(window, cx))
        }
        _ => false,
    }
}

fn focus_text(root: &mut SplatRoot) {
    match root.app.page {
        Page::World => root.pages.world.jump.resume_text = root.app.world_page.at.note,
        // Else `sessions::note::opens` places it.
        Page::Sessions if root.app.sessions.gv_templates_shown() => {
            root.pages.sessions.focus_template = true;
        }
        _ => {}
    }
}

/// Who has the keyboard after a move. Only a page change, a history step or a way out of Templates
/// gives it back to where it was in a visit. A session has a rule of its own: see
/// `sessions::note::opens`.
pub(super) fn keyboard(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let here = root.app.place().map(Visit);
    let keyboard = &mut root.keyboard;
    let last = std::mem::replace(&mut keyboard.last, here.clone());
    let by_act = std::mem::take(&mut keyboard.by_act);
    let Some(visit) = here else {
        return;
    };
    let session = root.app.page == Page::Sessions && !visit.0.is_templates();
    if session && last.as_ref().is_some_and(|last| last.0.is_templates()) {
        window.focus(&root.focus, cx);
    }
    let on_page = root.focus.is_focused(window);
    if last.as_ref() != Some(&visit) {
        let mut recent = keyboard.recent.iter();
        if session {
            use pages::sessions::note::{Was, opens_from};
            // A button of another page that leads here keeps the keyboard for the Undo of its act.
            // `Prep` and `End play` give it to the note, and to no other text of the page.
            let was = match recent.find(|(key, _)| *key == visit && on_page) {
                Some((_, At::Text)) => Was::InNote,
                Some((_, At::LeftNote)) => Was::InLeft,
                _ if by_act => Was::Elsewhere,
                Some((_, At::Canvas(origin))) => Was::At(origin.clone()),
                Some((_, At::Control(origin))) if origin.writing() => Was::At(origin.clone()),
                _ => Was::Elsewhere,
            };
            return opens_from(root, was, by_act, window, cx);
        }
        match recent.find(|(key, _)| *key == visit && on_page) {
            Some((_, At::Text)) => focus_text(root),
            Some((_, At::Control(origin) | At::Canvas(origin))) => {
                // The control can be gone, as the field of an amount is. Its tile is the next best.
                let origin = origin.clone();
                let tile = super::pages::screen::last_tile(root);
                let tile = tile.map(|tile| kit::pane_step::Origin::control(&tile));
                for to in [Some(origin), tile].into_iter().flatten() {
                    to.resume(&root.focus, window, cx);
                }
            }
            _ if on_page && !root.app.lookup.drawn() => {
                if let Some(tile) = super::pages::screen::last_tile(root) {
                    window.focus(&tile, cx);
                }
            }
            _ => {}
        }
        return;
    }
    // A menu may lead to another visit. Keep the place from before it opened.
    if on_page || !root.focus.contains_focused(window, cx) || kit::menu::any_open(window, cx) {
        return;
    }
    let target = if text_has_keyboard(root, window, cx) {
        Some(At::Text)
    } else if pages::sessions::note::left_editor(root).is_some_and(|n| n.focused(window, cx)) {
        Some(At::LeftNote)
    } else if root.ctx.get(super::PRESSED).is_none() || kit::field::typing(window) {
        let board = pages::canvas::board_focus(root);
        let card = board.is_some_and(|b| !b.is_focused(window) && b.contains_focused(window, cx));
        let at = if card { At::Canvas } else { At::Control };
        kit::pane_step::Origin::here(window, cx).map(at)
    } else {
        // A pointer can press another row before its click leaves this page.
        None
    };
    if let Some(target) = target {
        let recent = &mut root.keyboard.recent;
        recent.retain(|(key, _)| *key != visit);
        if recent.len() > crate::places::KEPT {
            recent.remove(0);
        }
        recent.push((visit, target));
    }
}

actions!(window_history, [Back, Forward]);

/// A raised card can hide its panel's hitbox. Use the visible bounds on bubble,
/// so Lookup (panel or tile) gets the press before the window.
pub(super) fn side_buttons(
    cx: &Context<SplatRoot>,
    step: fn(&mut SplatRoot, Step, &mut Window, &mut Context<SplatRoot>),
) -> gpui::Canvas<()> {
    let press = cx.listener(move |root, way: &NavigationDirection, window, cx| {
        let way = match way {
            NavigationDirection::Back => Step::Back,
            NavigationDirection::Forward => Step::Forward,
        };
        step(root, way, window, cx);
    });
    kit::on_paint(move |bounds, window, _| {
        let area = bounds.intersect(&window.content_mask().bounds);
        window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, window, cx| {
            if !phase.capture()
                && let MouseButton::Navigate(way) = event.button
                && area.contains(&event.position)
            {
                press(&way, window, cx);
            }
        });
    })
}

pub(super) fn listeners(surface: Surface, cx: &mut Context<SplatRoot>) -> Surface {
    surface
        .child(side_buttons(cx, |root, step, window, cx| {
            navigate(root, step, None, window, cx)
        }))
        .on_action(cx.listener(|root, _: &Back, window, cx| {
            navigate(root, Step::Back, None, window, cx);
        }))
        .on_action(cx.listener(|root, _: &Forward, window, cx| {
            navigate(root, Step::Forward, None, window, cx);
        }))
}

fn navigate(
    root: &mut SplatRoot,
    step: Step,
    choice: Option<&(usize, Place)>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    pages::library::dismiss_more(root, window, cx);
    if root.modal_open(window, cx) {
        return;
    }
    pages::canvas::history(root, true, window, cx);
    let from = root.app.page;
    if !root.places.go(step, choice, &mut root.app) {
        return;
    }
    if from != root.app.page
        || matches!(
            root.app.page,
            Page::World | Page::Sessions | Page::Encounters
        )
    {
        window.focus(&root.focus, cx);
    }
    if let Some(card) = root.places.card().cloned() {
        pages::canvas::return_to(root, card);
    }
    if root.app.page == Page::Party && root.places.on_sheet() {
        pages::party::uncover(root);
        root.pages.party.members.reset();
    }
    cx.notify();
}

/// After the page drew: the place that the window shows now.
pub(crate) fn observe(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) {
    root.pages.world.jump.resume_text = None;
    let preview = kit::pane_step::take_preview(window, cx);
    if root.places.observe_from(&root.app, preview) {
        root.ctx.request_repaint();
    }
    root.app.follow_form();
    pages::canvas::history(root, false, window, cx);
}

pub(crate) fn history(
    root: &mut SplatRoot,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> impl IntoElement {
    let in_lookup = pages::lookup::has_keyboard(root, window, cx);
    let arrows = [Step::Back, Step::Forward].map(|step| arrow(root, step, in_lookup, window, cx));
    kit::h_flex().flex_none().children(arrows)
}

fn arrow(
    root: &mut SplatRoot,
    step: Step,
    in_lookup: bool,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let (id, menu, name, key, empty) = match step {
        Step::Back => (
            "nav-back",
            "nav-back-menu",
            "Go back",
            " (Alt+Left)",
            "Back · No earlier page.",
        ),
        Step::Forward => (
            "nav-forward",
            "nav-forward-menu",
            "Go forward",
            " (Alt+Right)",
            "Forward · No later page.",
        ),
    };
    let to = root.places.way(step, &mut root.app);
    let go = |choice: Option<(usize, Place)>| {
        cx.listener(move |root, _: &ClickEvent, window, cx| {
            navigate(root, step, choice.as_ref(), window, cx);
        })
    };
    let blocked = to.is_none();
    let key = if in_lookup { "" } else { key };
    let hint = to.map_or_else(
        || empty.to_owned(),
        |to| match step {
            Step::Back => format!("Back to {to}{key}"),
            Step::Forward => format!("Forward to {to}{key}"),
        },
    );
    let button = kit::IconButton::history(id, step, name)
        .hint(hint)
        .blocked(blocked.then_some(empty))
        .on_click(go(None));
    let trigger = kit::v_flex().child(button);
    if blocked {
        return trigger;
    }
    if !kit::menu::is_open(&menu.into(), window, cx) {
        return trigger
            .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                kit::menu::open_popup(menu, window, cx);
            })
            .on_key_down(move |event, window, cx| {
                let key = &event.keystroke;
                let ctrl = key.modifiers.secondary(cx);
                let row = kit::key_table::find(kit::ROW_KEYS, &key.key, key.modifiers, ctrl);
                if row == Some(kit::RowAction::Menu) {
                    cx.stop_propagation();
                    kit::menu::open_popup(menu, window, cx);
                }
            });
    }
    let mut layer = kit::LayerMenu::new(menu.into());
    let visits: Vec<_> = root.places.visits(step, &mut root.app).collect();
    let visits = visits
        .into_iter()
        .map(|visit| (visit.1.label(&mut root.app), visit));
    let visits: Vec<_> = visits.collect();
    let mut previous = None;
    for (nth, (label, visit)) in visits.iter().enumerate() {
        let (title, page) = label;
        let mut item = kit::MenuItem::keyed(format!("{}:{title}", visit.0), title.clone())
            .on_click(go(Some((visit.0, visit.1.clone()))));
        if let Some(page) = *page {
            item = item.accessible_name(format!("{title} · {page}"));
            if previous != Some(page) {
                item = item.heading_before(page);
            }
            let twin = visits.iter().filter(|(other, _)| other == label).count() > 1;
            let source = twin.then(|| root.places.source(nth, visit.1, &root.app));
            if let Some(source) = source.flatten() {
                item = item.detail(source);
            }
        }
        previous = *page;
        layer = layer.item(item);
    }
    trigger.child(kit::layer::in_window(layer))
}
