//! The window's Back and Forward (`crate::places`): Alt+Left, Alt+Right and the mouse's side
//! buttons, on every page. The app's key table binds the two keys (`gui::keys`): while the
//! keyboard is inside Lookup, to Lookup's own Back and Forward (its deeper context), and the side
//! buttons over it are its own; everywhere else they step the window.
use crate::gui::{SplatRoot, kit};
use crate::history::Step;
use crate::places::Place;
use gpui::prelude::*;
use gpui::{Context, Window, actions};
use uuid::Uuid;

/// The keyboard belongs to a visit to this note in this campaign, never to the note
/// that happened to replace it. A reader can discard an old editor and rebuild it
/// with its saved selection, so remember writing separately from other controls.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Visit {
    page: crate::Page,
    campaign: Uuid,
    note: Option<Uuid>,
    world_view: Option<crate::world::page::View>,
    passage: u64,
}

enum At {
    WorldText,
    Control(kit::pane_step::Origin),
}

#[derive(Default)]
pub(super) struct Keyboard {
    last: Option<Visit>,
    recent: Vec<(Visit, At)>,
    lookup: kit::pane_step::Detour<Option<Visit>>,
}

/// Before the side panel or a form takes focus. Ordinary changes of list selection
/// keep focus in the list. Only a page change or a history step restores a visit.
pub(super) fn keyboard(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    use crate::Page;
    let page = root.app.page;
    let here = root.app.campaigns.active_id().map(|campaign| Visit {
        campaign,
        page,
        note: match page {
            Page::World => root.app.world_page.selected(),
            Page::Sessions => root.app.sessions.gv_selected(),
            _ => None,
        },
        world_view: (page == Page::World).then(|| root.app.world_page.view()),
        passage: if page == Page::World {
            root.app.world_page.passage()
        } else {
            0
        },
    });
    let keyboard = &mut root.keyboard;
    keyboard.lookup.show(
        here,
        root.app.lookup.place() == crate::lookup::Place::Panel,
        &root.focus,
        window,
        cx,
    );
    let last = std::mem::replace(&mut keyboard.last, here);
    let Some(visit) = here.filter(|_| matches!(page, Page::World | Page::Sessions)) else {
        return;
    };
    if last != here {
        if root.focus.is_focused(window)
            && let Some((_, target)) = keyboard.recent.iter().find(|(key, _)| *key == visit)
        {
            match target {
                At::WorldText => root.pages.world.jump.resume_text = visit.note,
                At::Control(origin) => origin.clone().resume(&root.focus, window, cx),
            }
        }
        return;
    }
    if root.focus.is_focused(window) || !root.focus.contains_focused(window, cx) {
        return;
    }
    let target = if page == Page::World && root.pages.world.jump.writing(window, cx).is_some() {
        At::WorldText
    } else if !window.last_input_was_keyboard() && !kit::field::typing(window) {
        // A pointer can press a different row or a rail item before its click leaves
        // this page. The next Back still belongs to the place that had the keyboard.
        return;
    } else if let Some(origin) = kit::pane_step::Origin::here(window, cx) {
        At::Control(origin)
    } else {
        return;
    };
    // Bound this window's keyboard history with its Back and Forward trail.
    let recent = &mut keyboard.recent;
    if let Some((key, at)) = recent.last_mut()
        && *key == visit
    {
        *at = target;
    } else {
        recent.retain(|(key, _)| *key != visit);
        if recent.len() == crate::places::KEPT + 1 {
            recent.remove(0);
        }
        recent.push((visit, target));
    }
}

actions!(
    window_history,
    [
        /// Alt+Left: back to the place the DM was before, in this window.
        Back,
        /// Alt+Right: forward to the place Back left.
        Forward,
    ]
);

/// Alt+Left at the root.
pub(crate) fn back(
    root: &mut SplatRoot,
    _: &Back,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    step(root, Step::Back, window, cx);
}

/// Alt+Right at the root.
pub(crate) fn forward(
    root: &mut SplatRoot,
    _: &Forward,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    step(root, Step::Forward, window, cx);
}

/// One step of the window's history, by key, side button or the rail arrows. Nothing
/// while a dialog or a menu is open, except the Library reader’s own actions.
pub(crate) fn step(
    root: &mut SplatRoot,
    step: Step,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    navigate(root, step, None, window, cx);
}

fn navigate(
    root: &mut SplatRoot,
    step: Step,
    choice: Option<&(usize, Place)>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    crate::gui::pages::library::dismiss_more(root, window, cx);
    if root.modal_open(window, cx) {
        return;
    }
    crate::gui::pages::canvas::history(root, true);
    if root.places.go(step, choice, &mut root.app) {
        if matches!(root.app.page, crate::Page::World | crate::Page::Sessions) {
            window.focus(&root.focus, cx);
        }
        if let Some(card) = root.places.card().cloned() {
            crate::gui::pages::canvas::return_to(root, card);
        }
        if root.app.page == crate::Page::Party && root.places.on_sheet() {
            crate::gui::pages::party::show_selected(root);
            root.pages.party.members.reset();
        }
        cx.notify();
    }
}

/// After the root drew the page: the place the window shows now.
pub(crate) fn observe(root: &mut SplatRoot) {
    // A destination without an editable body must not take focus on a later visit.
    root.pages.world.jump.resume_text = None;
    root.places.observe(&root.app);
    crate::gui::pages::canvas::history(root, false);
}

/// The two adjacent arrows beside the app name always step the window.
pub(crate) fn history(
    root: &mut SplatRoot,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> impl IntoElement {
    let in_lookup = crate::gui::pages::lookup::has_keyboard(root, window, cx);
    kit::h_flex()
        .flex_none()
        .children([Step::Back, Step::Forward].map(|step| {
            let (id, menu, name, key, empty) = match step {
                Step::Back => (
                    "nav-back",
                    "nav-back-menu",
                    "Go back",
                    "Alt+Left",
                    "Back · No earlier visit.",
                ),
                Step::Forward => (
                    "nav-forward",
                    "nav-forward-menu",
                    "Go forward",
                    "Alt+Right",
                    "Forward · No later visit.",
                ),
            };
            let destination = root.places.destination(step, &mut root.app);
            let available = destination.is_some();
            let hint = destination.map_or_else(
                || empty.to_owned(),
                |place| {
                    let (title, page) = place.label(&mut root.app);
                    let where_to =
                        page.map_or_else(|| title.clone(), |page| format!("{page} · {title}"));
                    let chord = if in_lookup {
                        String::new()
                    } else {
                        format!(" ({key})")
                    };
                    format!(
                        "{name} to {where_to}{chord}. Right-click or press Shift+F10 for visits."
                    )
                },
            );
            let go = |choice: Option<(usize, Place)>| {
                cx.listener(move |root, _: &gpui::ClickEvent, window, cx| {
                    navigate(root, step, choice.as_ref(), window, cx);
                })
            };
            let button = kit::IconButton::history(id, step, name)
                .hint(hint)
                .blocked((!available).then_some(empty))
                .on_click(go(None));
            let trigger = kit::v_flex().child(button);
            if !available {
                return trigger;
            }
            if !kit::menu::is_open(&menu.into(), window, cx) {
                return trigger
                    .on_mouse_down(gpui::MouseButton::Right, move |_, window, cx| {
                        kit::menu::open_popup(menu, window, cx);
                    })
                    .on_key_down(move |event, window, cx| {
                        let k = &event.keystroke;
                        if kit::key_table::find(
                            kit::ROW_KEYS,
                            &k.key,
                            k.modifiers,
                            k.modifiers.secondary(cx),
                        ) == Some(kit::RowGesture::Menu)
                        {
                            cx.stop_propagation();
                            kit::menu::open_popup(menu, window, cx);
                        }
                    });
            }
            let mut layer =
                kit::LayerMenu::new(menu.into()).height_limit(window.viewport_size().height / 2.);
            let visits: Vec<_> = root.places.visits(step, &mut root.app).collect();
            let labels: Vec<_> = visits
                .iter()
                .map(|(_, visit)| visit.label(&mut root.app))
                .collect();
            let mut counts = std::collections::HashMap::new();
            for label in &labels {
                *counts.entry(label).or_insert(0usize) += 1;
            }
            let mut previous = None;
            for ((offset, visit), label) in visits.into_iter().zip(&labels) {
                let (title, page) = label;
                let mut item = kit::MenuItem::keyed(format!("{offset}:{title}"), title.clone())
                    .one_line()
                    .on_click(go(Some((offset, visit.clone()))));
                if let Some(page) = *page {
                    item = item.accessible_name(format!("{title} · {page}"));
                    if previous != Some(page) {
                        item = item.heading_before(page);
                    }
                    if counts[label] > 1
                        && let Some(source) = visit.source(&root.app)
                    {
                        item = item.detail(source);
                    }
                }
                previous = *page;
                layer = layer.item(item);
            }
            trigger.child(kit::layer::in_window(layer))
        }))
}
