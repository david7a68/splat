//! What a new campaign shows in place of the grid: three steps, each with what the campaign has.
use super::super::sessions::{new_label, planner};
use crate::Page;
use crate::gui::theme::{L, M, S, Type, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{AnyElement, Context, Div, IntoElement, ParentElement, Pixels, Styled, Window, div, px};

/// What the page shows for a campaign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum First {
    Steps,
    /// The first read of the fights is on its way, so Splat does not know yet.
    Reading,
    Grid,
}

/// The steps show only when Splat read everything that can hold a use of the screen, and found
/// none. A DM who has a fight, a session, an event or tiles of their own keeps the grid, and so
/// does each campaign with a fault.
pub(super) fn first(root: &SplatRoot) -> First {
    let (app, screen) = (&root.app, &root.pages.screen);
    let unused = app.page == Page::Screen
        && app.campaigns.active_id().is_some()
        && !screen.arranging
        && screen.placement.is_none()
        && app.screen.screen().is_ok()
        && !app.screen.has_file()
        && app.sessions.known_empty()
        && app.timeline.unreadable().is_none()
        && app.timeline.events().is_empty()
        && app.encounters.saved_runs().is_empty();
    match app.encounters.fights_known().filter(|_| unused) {
        Some(true) => First::Steps,
        None if unused => First::Reading,
        _ => First::Grid,
    }
}

struct Step {
    /// What the campaign has, when the step is done.
    done: Option<String>,
    button: kit::Button,
    help: &'static str,
}

/// The widest button, so the words after the buttons start on one line.
const BUTTONS: Pixels = px(176.);
/// Two lines of help, so a row keeps its height when the help wraps or a count takes its place.
const ROW: Pixels = px(40.);

fn steps(root: &SplatRoot, cx: &Context<SplatRoot>) -> [Step; 3] {
    let has = |count: usize, one: &str, many: &str| {
        (count > 0).then(|| crate::design::count(count, one, many))
    };
    let party = root.app.party.member_count();
    let encounters = root.app.encounters.planned_count();
    let done = [
        has(party, "character", "characters"),
        has(encounters, "encounter", "encounters"),
        None,
    ];
    let next = done.iter().position(Option::is_none);
    // A vault can have its sessions already. The Session page says how to use them.
    let old = root.app.sessions.old_notes().count();
    let label = new_label(&root.app.sessions);
    let button = |at, id, label| kit::Button::primary_when(next == Some(at), id, label);
    let [party, encounter, session] = done;
    let built = encounter.is_some();
    [
        Step {
            done: party,
            button: button(0, "screen-start-party", "Add the party")
                .on_click(cx.listener(|root, _, _, cx| root.show_page(Page::Party, cx))),
            help: "Type the characters, or read them from D&D Beyond.",
        },
        Step {
            done: encounter,
            button: button(1, "screen-start-encounter", "Build an encounter").on_click(
                cx.listener(move |root, _, _, cx| {
                    if built {
                        return root.show_page(Page::Encounters, cx);
                    }
                    let asks = &mut root.app.encounters.asks;
                    asks.push(crate::requests::Ask::NewEncounter);
                    cx.notify();
                }),
            ),
            help: "Choose the creatures of a first fight.",
        },
        match old {
            0 => Step {
                done: session,
                button: button(2, "screen-start-session", label)
                    .opens_form()
                    .hint(kit::new_key::hint(label))
                    .on_click(kit::clicked(cx, planner::start_new_session)),
                help: "Write the plan. Then this page shows it while you play.",
            },
            _ => Step {
                done: session,
                button: button(2, "screen-start-session", "Use old sessions")
                    .on_click(cx.listener(|root, _, _, cx| root.show_page(Page::Sessions, cx))),
                help: "The session folder has notes from before Splat.",
            },
        },
    ]
}

/// The first step that is not done is the loudest, and it has the keyboard.
pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let press = kit::on_act(cx, planner::start_new_session);
    kit::new_key::claim(new_label(&root.app.sessions), press, window, cx);
    let steps = steps(root, cx);
    let next = steps.iter().position(|step| step.done.is_none());
    let rows = steps.into_iter().enumerate().map(|(at, step)| {
        let mut button = step.button;
        if next == Some(at) {
            let focus = kit::focus::own_stop(&"screen-start-next".into(), window, cx);
            button = button.focus_handle(&focus);
            kit::pane_step::home(focus, window, cx);
        }
        row(at + 1, step.done, button, step.help)
    });
    let steps = kit::v_flex().w_full().children(rows);
    let name = root.app.campaigns.switcher_label();
    let says = Page::Screen.says(Some("Start with these steps, in any order."));
    let title = format!("“{name}” is ready");
    let ready = kit::empty_state(icons::SCREEN, title, says, None::<Div>);
    // The steps are wider than the words over them, so the help of a step stands on one line.
    let tiles = kit::Button::quiet("screen-start-tiles", "Show the tiles")
        .hint("Use the DM screen without these steps")
        .on_click(cx.listener(|root, _, _, cx| {
            let kept = root.app.screen.keep_built_in();
            super::taken(root, kept);
            cx.notify();
        }));
    let tiles = kit::button::flush_line([tiles]);
    let empty = kit::v_flex().w_full().gap(S);
    let empty = empty.child(ready).child(steps).child(tiles);
    kit::v_flex()
        .size_full()
        .child(kit::Header::new(Page::Screen.name()).draw(root.page_width(window, cx), window, cx))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(kit::scroll_column("screen-start", empty)),
        )
        .into_any_element()
}

fn row(number: usize, done: Option<String>, button: kit::Button, help: &'static str) -> Div {
    let c = colors();
    let mark = match done {
        Some(_) => kit::icon(icons::OK, Type::Small, c.result.success).into_any_element(),
        None => kit::secondary_text(number.to_string()).into_any_element(),
    };
    kit::h_flex()
        .w_full()
        .min_h(ROW)
        .gap(M)
        .child(div().w(L).flex_none().child(mark))
        .child(kit::h_flex().w(BUTTONS).flex_none().child(button))
        .child(
            kit::secondary_text(done.unwrap_or_else(|| help.to_owned()))
                .flex_1()
                .min_w_0(),
        )
}
