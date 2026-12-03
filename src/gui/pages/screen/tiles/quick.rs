//! The quick-action tile, `Quick actions`: the quick actions chosen in its settings
//! (`screen::QuickActions`, each by its `trackers::ActionRef`), in the settings' order, as
//! secondary buttons that wrap. A press goes through the trackers' own press
//! (`Trackers::press_quick`): an action that asks opens its amount field in the button's place,
//! by the trackers' one amount state; any other is pressed as Trackers presses it. The result and
//! its Undo are the trackers' one kept result, in this tile's footer (`super::trackers_footer`).
//! The digits 1 to 9 press action N while the tile has the keyboard; a digit typed in a field is
//! the field's (`keys::key_down`). A chosen action no longer in play keeps its place as its name,
//! muted and not a button, and its digit does nothing; the file keeps its reference. With none
//! chosen: `No quick actions chosen`.
//!
//! **Settings.** One checkbox for each quick action in play, in the trackers' order, then each
//! chosen one no longer in play. The tile's order is the order the DM ticks them; each ticked box
//! shows its key (`Key 1`).
//!
//! **Cost.** The actions in play are worked out once for each trackers revision (`Kept`).
use super::super::tile::{Body, Room, View};
use crate::design::memo::{Memo, Revision};
use crate::gui::pages::trackers::{act, measure};
use crate::gui::theme::{Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::screen::{Kind, QuickActions, TileKey};
use crate::trackers::ActionRef;
use crate::trackers::view::QuickAction;
use gpui::{AnyElement, Context, ElementId, IntoElement, ParentElement, Styled, Window, div, px};
use std::sync::Arc;

/// The words of a quick-action tile with no action chosen.
pub(crate) const NONE_CHOSEN: &str = "No quick actions chosen";

/// What the quick-action tile keeps from frame to frame: the quick actions in play, by the
/// trackers' revision.
#[derive(Default)]
pub(crate) struct Kept {
    in_play: Memo<Revision, Arc<Vec<QuickAction>>>,
}

/// A quick-action tile's settings in progress: the chosen actions, in the order the DM ticked
/// them.
pub(crate) struct Draft {
    chosen: Vec<ActionRef>,
}

impl Draft {
    pub(super) fn of(quick: &QuickActions) -> Self {
        Self {
            chosen: quick.actions.clone(),
        }
    }

    pub(super) fn kind(&self) -> Kind {
        Kind::QuickActions(QuickActions {
            actions: self.chosen.clone(),
        })
    }

    /// Tick or untick `action`: a ticked one goes last.
    fn toggle(&mut self, action: &ActionRef) {
        match self.chosen.iter().position(|chosen| chosen == action) {
            Some(at) => {
                self.chosen.remove(at);
            }
            None => self.chosen.push(action.clone()),
        }
    }
}

/// The quick actions in play, from the tile's kept list while the trackers did not change.
fn in_play(
    root: &mut SplatRoot,
    key: &TileKey,
    cx: &mut Context<SplatRoot>,
) -> Arc<Vec<QuickAction>> {
    let revision = root.app.trackers.revision();
    let trackers = &root.app.trackers;
    root.pages
        .screen
        .tile(key, cx)
        .kind
        .quick
        .in_play
        .get_or(revision, || {
            Arc::new(crate::trackers::view::quick_actions(trackers))
        })
        .clone()
}

/// The chosen action `reference` as it is in play, or `None` when it is not.
fn found<'a>(actions: &'a [QuickAction], reference: &ActionRef) -> Option<&'a QuickAction> {
    actions.iter().find(|action| action.reference == *reference)
}

/// The tile.
pub(super) fn view(
    root: &mut SplatRoot,
    quick: &QuickActions,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    if quick.actions.is_empty() {
        return View::body(Body::Empty {
            words: NONE_CHOSEN.into(),
            action: None,
        });
    }
    if let Some(fault) = super::trackers_fault(&root.app.trackers) {
        return View::body(Body::Missing(fault));
    }
    let actions = in_play(root, &room.key, cx);
    let c = colors();
    let name = format!("{}-{}", room.key.grid().0, room.key.tile().0);
    let asking = root.app.trackers.asking().map(|(key, line, label, typed)| {
        (
            ActionRef {
                tracker: key.to_owned(),
                line: line.map(str::to_owned),
                label: label.to_owned(),
            },
            typed.to_owned(),
        )
    });
    let mut buttons: Vec<AnyElement> = Vec::with_capacity(quick.actions.len());
    for (n, reference) in quick.actions.iter().enumerate() {
        let words = reference.words();
        let id = ElementId::Name(format!("screen-quick-{name}-{n}").into());
        let Some(action) = found(&actions, reference) else {
            buttons.push(
                div()
                    .min_h(Density::Read.control())
                    .flex()
                    .items_center()
                    .child(kit::text(
                        Type::Small,
                        c.muted,
                        format!("{words} (not in play)"),
                    ))
                    .into_any_element(),
            );
            continue;
        };
        let at = action.at;
        if let Some((_, typed)) = asking.as_ref().filter(|(asked, _)| asked == reference) {
            let focus = root.app.trackers.take_focus_asking();
            buttons.push(
                kit::TextField::new(id, typed.clone())
                    .placeholder("Amount")
                    .name(words.clone())
                    .width(measure::button_width(window, &words, false).max(px(64.0)))
                    .focus(focus)
                    .on_change(cx.listener(|root, words: &str, _, cx| {
                        root.app.trackers.set_typed(words);
                        cx.notify();
                    }))
                    .on_enter(act(cx, move |root| root.app.trackers.end_asking(true, at)))
                    .on_escape(act(cx, move |root| root.app.trackers.end_asking(false, at)))
                    .on_blur(act(cx, move |root| root.app.trackers.end_asking(false, at)))
                    .into_any_element(),
            );
            continue;
        }
        let hint = match n {
            0..=8 => format!("{words} ({})", n + 1),
            _ => words.clone(),
        };
        let pressed = reference.clone();
        buttons.push(
            kit::Button::secondary(id, words)
                .hint(hint)
                .density(Density::Read)
                .on_click(cx.listener(move |root, _, _, cx| {
                    root.app
                        .trackers
                        .press_quick(&pressed.tracker, pressed.line.as_deref(), at);
                    cx.notify();
                }))
                .into_any_element(),
        );
    }
    View::body(Body::Content(
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(S)
            .w_full()
            .children(buttons)
            .into_any_element(),
    ))
}

/// A digit 1 to 9 presses chosen action N while the tile has the keyboard; one no longer in
/// play does nothing.
pub(super) fn key(root: &mut SplatRoot, quick: &QuickActions, key: &str) -> bool {
    let Some(n) = key.parse::<usize>().ok().filter(|n| (1..=9).contains(n)) else {
        return false;
    };
    let Some(reference) = quick.actions.get(n - 1) else {
        return true;
    };
    let actions = crate::trackers::view::quick_actions(&root.app.trackers);
    if let Some(action) = found(&actions, reference) {
        root.app
            .trackers
            .press_quick(&reference.tracker, reference.line.as_deref(), action.at);
    }
    true
}

/// The settings form: one checkbox for each quick action in play, in the trackers' order, then
/// each chosen action no longer in play; a ticked box shows its key.
pub(super) fn form(root: &SplatRoot, draft: &Draft, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let in_play = crate::trackers::view::quick_actions(&root.app.trackers);
    let mut boxes: Vec<(ActionRef, String)> = in_play
        .iter()
        .map(|action| {
            (
                action.reference.clone(),
                format!("{} · {}", action.reference.words(), action.tracker),
            )
        })
        .collect();
    for chosen in &draft.chosen {
        if found(&in_play, chosen).is_none() {
            boxes.push((chosen.clone(), format!("{} (not in play)", chosen.words())));
        }
    }
    let mut column = div().flex().flex_col().gap(XS).child(kit::help(
        "The tile shows them in the order you tick them. Keys 1 to 9 press the first nine.",
    ));
    if boxes.is_empty() {
        column = column.child(kit::text(
            Type::Body,
            c.muted,
            "No quick actions are in play.",
        ));
    }
    for (slot, (reference, words)) in boxes.into_iter().enumerate() {
        let place = draft.chosen.iter().position(|chosen| *chosen == reference);
        let toggled = reference.clone();
        let checkbox = kit::Checkbox::new(
            ElementId::Name(format!("screen-settings-quick-{slot}").into()),
            words,
            place.is_some(),
        )
        .on_click(cx.listener(move |root, _, window, cx| {
            if let Some(super::Draft::QuickActions(draft)) =
                super::super::settings::draft_mut(root, window)
            {
                draft.toggle(&toggled);
            }
            cx.notify();
        }));
        column = column.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(S)
                .child(checkbox)
                .children(
                    place
                        .filter(|at| *at < 9)
                        .map(|at| kit::text(Type::Small, c.muted, format!("Key {}", at + 1))),
                ),
        );
    }
    column.into_any_element()
}
