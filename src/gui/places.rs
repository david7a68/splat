//! The window's Back and Forward, and the place of the keyboard in each note visited.
use crate::gui::{SplatRoot, Surface, kit, pages};
use crate::history::Step;
use crate::places::Place;
use crate::{Page, world::page::View};
use gpui::prelude::*;
use gpui::{ClickEvent, Context, MouseButton, NavigationDirection, Window, actions};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Visit {
    page: Page,
    campaign: Uuid,
    note: Option<Uuid>,
    world_view: Option<View>,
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

/// Only a page change or a history step gives the keyboard back to where it was in a visit.
pub(super) fn keyboard(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let app = &root.app;
    let (page, world) = (app.page, app.page == Page::World);
    let here = app.campaigns.active_id().map(|campaign| Visit {
        campaign,
        page,
        note: match page {
            Page::World => app.world_page.selected(),
            Page::Sessions => app.sessions.gv_selected(),
            _ => None,
        },
        world_view: world.then(|| app.world_page.view()),
        passage: if world { app.world_page.passage() } else { 0 },
    });
    let beside = root.lookup_beside();
    let keyboard = &mut root.keyboard;
    keyboard.lookup.show(here, beside, &root.focus, window, cx);
    let last = std::mem::replace(&mut keyboard.last, here);
    let Some(visit) = here else {
        return;
    };
    let on_page = root.focus.is_focused(window);
    let recent = &mut keyboard.recent;
    if last != here {
        let target = recent.iter().find(|(key, _)| *key == visit);
        match target.filter(|_| on_page) {
            Some((_, At::WorldText)) => root.pages.world.jump.resume_text = visit.note,
            Some((_, At::Control(origin))) => origin.clone().resume(&root.focus, window, cx),
            None => {}
        }
        return;
    }
    if on_page || !root.focus.contains_focused(window, cx) {
        return;
    }
    let target = if world && root.pages.world.jump.writing(window, cx).is_some() {
        Some(At::WorldText)
    } else if root.ctx.get(super::PRESSED).is_none() || kit::field::typing(window) {
        kit::pane_step::Origin::here(window, cx).map(At::Control)
    } else {
        // A pointer can press another row before its click leaves this page.
        None
    };
    if let Some(target) = target {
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
    pages::canvas::history(root, true);
    let from = root.app.page;
    if !root.places.go(step, choice, &mut root.app) {
        return;
    }
    if from != root.app.page || matches!(root.app.page, Page::World | Page::Sessions) {
        window.focus(&root.focus, cx);
    }
    if let Some(card) = root.places.card().cloned() {
        pages::canvas::return_to(root, card);
    }
    if root.app.page == Page::Party && root.places.on_sheet() {
        pages::party::show_selected(root);
        root.pages.party.members.reset();
    }
    cx.notify();
}

/// After the page drew: the place that the window shows now.
pub(crate) fn observe(root: &mut SplatRoot) {
    root.pages.world.jump.resume_text = None;
    root.places.observe(&root.app);
    pages::canvas::history(root, false);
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
            "Back · No earlier visit.",
        ),
        Step::Forward => (
            "nav-forward",
            "nav-forward-menu",
            "Go forward",
            " (Alt+Right)",
            "Forward · No later visit.",
        ),
    };
    let to = root.places.destination(step, &mut root.app);
    let to = to.map(|place| match place.label(&mut root.app) {
        (title, Some(page)) => format!("{page} · {title}"),
        (title, None) => title,
    });
    let go = |choice: Option<(usize, Place)>| {
        cx.listener(move |root, _: &ClickEvent, window, cx| {
            navigate(root, step, choice.as_ref(), window, cx);
        })
    };
    let blocked = to.is_none();
    let key = if in_lookup { "" } else { key };
    let hint = to.map_or_else(
        || empty.to_owned(),
        |to| format!("{name} to {to}{key}. Right-click or press Shift+F10 for visits."),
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
    for (label, visit) in &visits {
        let (title, page) = label;
        let mut item = kit::MenuItem::keyed(format!("{}:{title}", visit.0), title.clone())
            .on_click(go(Some((visit.0, visit.1.clone()))));
        if let Some(page) = *page {
            item = item.accessible_name(format!("{title} · {page}"));
            if previous != Some(page) {
                item = item.heading_before(page);
            }
            let twin = visits.iter().filter(|(other, _)| other == label).count() > 1;
            if let Some(source) = visit.1.source(&root.app).filter(|_| twin) {
                item = item.detail(source);
            }
        }
        previous = *page;
        layer = layer.item(item);
    }
    trigger.child(kit::layer::in_window(layer))
}
