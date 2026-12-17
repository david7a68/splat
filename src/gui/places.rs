//! The window's Back and Forward (`crate::places`): Alt+Left, Alt+Right and the mouse's side
//! buttons, on every page. The app's key table binds the two keys (`gui::keys`): while the
//! keyboard is inside Lookup, to Lookup's own Back and Forward (its deeper context), and the side
//! buttons over it are its own; everywhere else they step the window.
use crate::gui::{SplatRoot, kit};
use crate::history::Step;
use crate::places::Place;
use gpui::prelude::*;
use gpui::{Context, Window, actions};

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
    if root.places.go(step, choice, &mut root.app) {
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
    root.places.observe(&root.app);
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
