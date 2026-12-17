//! Trackers, a view of Lookup. Lookup's
//! panel draws it while `root.app.lookup.on_trackers()`: the Due rows, the pinned trackers in the
//! note's order, then `More trackers`, in one scroll area, with the results in the panel's
//! message footer. Every press is one act, which the shell applies after the frame's draw
//! (`Splat::apply_tracker_act`).
//!
//! The words come from the trackers crate (`view::due_parts`, `view::line_words`,
//! `view::messages`); this view lays them out and keeps what it worked out by the trackers'
//! revision, so a quiet frame measures nothing.
pub(crate) mod history;
pub(crate) mod measure;
#[cfg(test)]
pub(crate) mod tests;

use crate::design::memo::Revision;
use crate::design::outcome::{fault_words, plain::fault_tone};
use crate::gui::theme::{
    CONTROL_HEIGHT, Density, FOCUS_WIDTH, L, M, RADIUS_CONTROL, S, Type, XS, colors,
};
use crate::gui::{SplatRoot, icons, kit};
use crate::trackers::ledger::NoticeRef;
use crate::trackers::view::{
    Act, ActOn, Asked, AskedIn, Asker, AskingView, DueRow, HouseRuleStep, LineWords,
    MAKE_HOUSE_RULE, RULES_ROUTE, TrackerLine, TrackerPress, house_rule_step,
};
use crate::trackers::{TrackerFault, Trackers};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

/// The placeholder of a line's value field, and the start of its value button's name.
pub(crate) const SET_VALUE: &str = "Set value";

/// Both the button and its amount field wrap as one item of the same width.
fn action_slot(width: Pixels) -> gpui::Div {
    kit::flex_row().w(width).max_w_full()
}

pub(crate) fn quick_button(button: kit::Button, width: Option<Pixels>) -> AnyElement {
    let button = button.fit();
    match width {
        Some(width) => action_slot(width)
            .child(button.full_width())
            .into_any_element(),
        None => button.into_any_element(),
    }
}

/// Show the exact field frame when a key opens it in place. On that first
/// frame the input asks the scroll column for extra space around its text,
/// before the kit sees the new focus. An already visible row must stay put.
fn number_slot(window: &Window, field: kit::TextField, width: Pixels, focus: bool) -> gpui::Div {
    div()
        .flex_none()
        .w(width)
        .h(CONTROL_HEIGHT)
        .child(
            field
                .trailing(kit::secondary_text("Enter"))
                .tight()
                .width(width),
        )
        .children(
            (focus && window.last_input_was_keyboard())
                .then(|| kit::reveal::reveal(kit::reveal::Align::Least)),
        )
}

/// An action's amount field in its button's place, in every view that offers it (Trackers, a DM
/// screen tile): the action's name, then the field, at a button's height. The name stays while
/// the DM types, so the DM sees which action gets the amount.
pub(crate) fn amount_in_place(
    window: &Window,
    words: &str,
    field: kit::TextField,
    width: Pixels,
    invalid: bool,
    focus: bool,
) -> AnyElement {
    // At the minimum tile width keep room for both the shortened name and the input.
    let available = width - S - crate::gui::theme::MIN_TARGET;
    let field = field.placeholder("Amount").name(words.to_owned());
    let line = kit::h_flex()
        .w_full()
        .gap(S)
        .h(Density::Read.control())
        .child(
            kit::text::one_line(Type::Strong, colors().text, words.to_owned())
                .flex_1()
                .min_w_0(),
        )
        .child(number_slot(
            window,
            field,
            measure::amount_width(window).min(available),
            focus,
        ));
    action_slot(width)
        .child(
            kit::v_flex()
                .w_full()
                .child(line)
                .children(invalid.then(number_help)),
        )
        .into_any_element()
}

fn number_help() -> impl IntoElement {
    kit::Message::new(
        crate::design::Tone::Warning,
        "Type a whole number. Enter applies it. Escape cancels.",
    )
    .small()
}

/// This area's GPUI-only state, kept in `root.pages.trackers`.
#[derive(Default)]
pub struct State {
    /// What the view worked out for the trackers' revision: the Due rows' words, each tracker's
    /// lines and the panel's columns.
    laid: Option<Laid>,
    /// A rail or result link, consumed once by the next layout in either host.
    jump: Option<NoticeRef>,
    /// Start with every tracker visible. A fold is the DM's choice.
    more_folded: bool,
    /// A local search never changes the entry held by Lookup.
    find: String,
    /// Kept across a switch to the reader or a close. Only a notice jump starts at the top.
    scroll: ScrollHandle,
    keyboard: TrackerKeyboard,
    /// The quick action pressed last, held under a still pointer while a Due row comes or goes
    /// above it.
    hold: Rc<Hold>,
    /// The open sections of tracker histories in a reader, by note and member key.
    #[allow(
        dead_code,
        reason = "World’s reader draws the histories (`history::render`)"
    )]
    pub(crate) history_open: HashSet<history::ShownKey>,
    /// The rows of each open history that its last frame found in or near the reader's view
    /// (`history::rows_in_view`): only those are built.
    pub(crate) history_shown: history::Shown,
    history_menu: history::Previews,
    deleting: Option<history::Review>,
}

/// The control survives a change of host by identity. Its GPUI handle only
/// lives while the control is drawn. A missing target falls back to Search.
#[derive(Default)]
struct TrackerKeyboard {
    last: RefCell<Option<ElementId>>,
    resume: Cell<bool>,
}

impl TrackerKeyboard {
    fn control(
        &self,
        id: &ElementId,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> gpui::FocusHandle {
        let focus = kit::focus::own_stop(id, window, cx);
        if self.resume.get() && self.last.borrow().as_ref() == Some(id) {
            self.resume.set(false);
            window.focus(&focus, cx);
        }
        if focus.is_focused(window) {
            self.last.replace(Some(id.clone()));
        }
        focus
    }
}

/// Every quick action moves by the same amount when notices come or go. Measure one
/// point just above the trackers, after the heading and its space, for the whole view.
#[derive(Default)]
struct Hold {
    top: Cell<Pixels>,
    held: Cell<Option<Held>>,
    /// Extra height after the content so even a short view can keep the action in place.
    room: Cell<Pixels>,
}

#[derive(Clone, Copy)]
struct Held {
    top: Pixels,
    frames: u8,
}

impl Hold {
    fn press(&self) {
        // A press is applied after the view draws. Stop waiting after a few frames if it
        // changes no notice, so a later scroll belongs to the DM.
        self.held.set(Some(Held {
            top: self.top.get(),
            frames: 4,
        }));
    }

    fn frame(&self, scroll: &ScrollHandle) {
        if let Some(held) = self.held.get() {
            self.held.set((held.frames > 1).then_some(Held {
                frames: held.frames - 1,
                ..held
            }));
        } else if self.room.get() > px(0.0) {
            // As the DM scrolls back up, give back the room no longer in use.
            let spare = scroll.max_offset().y + scroll.offset().y;
            self.room.set(if scroll.offset().y == px(0.0) {
                px(0.0)
            } else {
                (self.room.get() - spare).clamp(px(0.0), self.room.get())
            });
        }
    }

    fn seen(&self, top: Pixels, scroll: &ScrollHandle, window: &mut Window) {
        self.top.set(top);
        let Some(held) = self.held.get() else { return };
        let moved = top - held.top;
        if moved.abs() < px(0.5) {
            return;
        }
        self.held.set(None);
        let offset = scroll.offset();
        let wanted = (offset.y - moved).min(px(0.0));
        // A zero maximum scroll can hide spare space. Measure the actual column so the
        // gap covers both that space and the distance the action needs to move.
        if wanted == px(0.0) {
            self.room.set(px(0.0));
        } else if let Some(content) = scroll.bounds_for_item(0) {
            let short = scroll.bounds().size.height - content.size.height - wanted;
            self.room.set((self.room.get() + short).max(px(0.0)));
        }
        scroll.set_offset(gpui::point(offset.x, wanted));
        window.refresh();
    }
}

/// The lines stand above their actions, so a wider number never moves a button.
struct TrackerView {
    key: String,
    note: uuid::Uuid,
    name: String,
    grouped: bool,
    pin: bool,
    lines: Vec<LineWords>,
    /// Each action keeps its width when the keyboard gives it a thicker border.
    actions: Vec<ActionView>,
    fault: Option<String>,
}

struct ActionView {
    label: String,
    width: Pixels,
    marked: bool,
    asks: bool,
}

struct Laid {
    revision: Revision,
    due: Vec<DueRow>,
    days: std::collections::HashMap<String, usize>,
    trackers: Vec<TrackerView>,
    inline: HashSet<(Option<uuid::Uuid>, String)>,
    /// Keep the current numbers on one right edge, even beside a goal.
    goal: Pixels,
}

fn cached_layout<'a>(
    cache: &'a mut Option<Laid>,
    trackers: &Trackers,
    window: &Window,
) -> &'a Laid {
    let revision = trackers.revision();
    if cache.as_ref().is_some_and(|laid| laid.revision != revision) {
        *cache = None;
    }
    cache.get_or_insert_with(|| build_layout(trackers, revision, window))
}

fn build_layout(trackers: &Trackers, revision: Revision, window: &Window) -> Laid {
    let rules = &trackers.rules;
    let mut goal = px(0.0);
    let mut inline = HashSet::new();
    let rows = rules
        .trackers
        .iter()
        .map(|tracker| {
            let def = match &tracker.def {
                Ok(def) => def,
                Err(error) => {
                    let (name, pin, fault) = crate::trackers::history::member_problem(
                        rules,
                        tracker.note,
                        &tracker.key,
                        error,
                    );
                    inline.insert((Some(tracker.note), fault));
                    return TrackerView {
                        key: tracker.key.clone(),
                        note: tracker.note,
                        name,
                        grouped: false,
                        pin,
                        lines: Vec::new(),
                        actions: Vec::new(),
                        fault: Some(error.clone()),
                    };
                }
            };
            let labels = def.repeated_labels();
            if let Some(end) = def.goal {
                goal =
                    goal.max(measure::width(window, Type::Small, &format!("/ {end}")).ceil() + XS);
            }
            TrackerView {
                fault: None,
                key: tracker.key.clone(),
                note: tracker.note,
                name: def.name.clone(),
                grouped: !def.per.is_empty(),
                pin: def.pin,
                lines: crate::trackers::view::line_words(rules, &trackers.state, &tracker.key, def),
                actions: def
                    .quick
                    .iter()
                    .map(|quick| {
                        let marked = labels.contains(quick.label.as_str());
                        let asks = quick.asks();
                        let label = crate::trackers::ActionRef::of(&tracker.key, None, quick)
                            .button_words(marked, asks);
                        let width = if asks {
                            measure::amount_slot(window, &label)
                        } else {
                            measure::width(window, Type::Body, &label).ceil()
                                + (M + FOCUS_WIDTH) * 2.0
                        };
                        ActionView {
                            label,
                            width,
                            marked,
                            asks,
                        }
                    })
                    .collect(),
            }
        })
        .collect();
    Laid {
        revision,
        due: crate::trackers::view::due_rows(trackers),
        days: rules
            .day_marks
            .iter()
            .enumerate()
            .map(|(at, day)| (day.key.clone(), at))
            .collect(),
        trackers: rows,
        inline,
        goal,
    }
}

/// Both the rail and a result can bring a notice into the window's one Trackers view.
/// An explicit jump ends the quick action's hold even when Trackers is already open.
pub(crate) fn show(root: &mut SplatRoot, notice: Option<NoticeRef>) {
    if super::screen::request_trackers(root, notice.clone()) {
        return;
    }
    match root.app.lookup.place() {
        crate::lookup::Place::Arranged => return,
        crate::lookup::Place::Tile => super::screen::reveal_lookup(root),
        _ => root.app.notes_give_way(),
    }
    root.app.lookup.show_trackers();
    let state = &mut root.pages.trackers;
    state.keyboard.resume.set(false);
    state.jump = notice;
    state.find.clear();
    state.start_at_top();
}

pub(crate) fn resume_amount(root: &mut SplatRoot) {
    show(root, None);
    root.pages.trackers.more_folded = false;
    root.app.trackers.resume_asking();
}

/// The visible values in the Arrange preview. Never open an amount field or consume a jump.
pub(crate) fn preview_data(root: &mut SplatRoot, window: &Window, limit: usize) -> Vec<String> {
    let state = &mut root.pages.trackers;
    let laid = cached_layout(&mut state.laid, &root.app.trackers, window);
    let due = laid.due.iter().map(|row| row.parts.words.clone());
    let values = laid
        .trackers
        .iter()
        .filter(|tracker| tracker.pin || !state.more_folded)
        .flat_map(|tracker| {
            tracker.lines.iter().map(move |line| {
                let name = if tracker.grouped {
                    format!("{} · {}", tracker.name, line.name)
                } else {
                    line.name.clone()
                };
                format!("{name} · {}", line.number)
            })
        });
    due.chain(values).take(limit).collect()
}

/// A normal toggle returns to the last control. A jump to a particular notice
/// (`show`) takes precedence over this request.
pub(crate) fn toggle(root: &mut SplatRoot) {
    if super::screen::request_trackers(root, None)
        || root.app.lookup.place() == crate::lookup::Place::Arranged
    {
        return;
    }
    if root.app.lookup.place() != crate::lookup::Place::Tile {
        root.app.notes_give_way();
    } else {
        super::screen::reveal_lookup(root);
    }
    root.app.lookup.toggle_trackers();
    let state = &mut root.pages.trackers;
    state.jump = None;
    let amount =
        root.app.lookup.on_trackers() && root.app.trackers.takes_escape(&AskedIn::Trackers);
    if amount {
        root.app.trackers.resume_asking();
    }
    state
        .keyboard
        .resume
        .set(root.app.lookup.on_trackers() && !amount);
    state.hold.held.take();
}

impl State {
    fn start_at_top(&mut self) {
        self.hold.held.take();
        self.hold.room.set(px(0.0));
        self.scroll.set_offset(gpui::Point::default());
    }
}

/// A ticket belongs to the result, whichever copy of that result the DM pressed.
pub(crate) fn press_footer(
    root: &mut SplatRoot,
    from: AskedIn,
    press: TrackerPress,
    ticket: &crate::design::results::Ticket,
) {
    if press == TrackerPress::UndoAct
        && root.app.trackers.result_origin() == Some(&AskedIn::Trackers)
        && matches!(root.app.trackers.newest_on(), Some(ActOn::Pressed(_)))
    {
        root.pages.trackers.hold.press();
    }
    let asker = root.app.trackers.asker(from);
    if let Some(notice) = root.app.trackers.press_footer(press, ticket, asker, |id| {
        root.app.sessions.gv_note_of(id).map(|note| note.number)
    }) {
        show(root, Some(notice));
    }
}

/// The title, search and Trackers view. The DM screen’s Lookup tile has its own sides and no Close.
pub(crate) fn render_view(
    root: &mut SplatRoot,
    tile: Option<Pixels>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let back = root.app.lookup.trackers_hold_something().then(|| {
        // Never an icon alone: a quiet `Back` with its icon.
        kit::Button::quiet("trackers-back", "Back")
            .icon(icons::HISTORY_BACK)
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| {
                root.app.lookup.back_from_trackers();
            }))
    });
    let title = kit::h_flex()
        .gap(S)
        .min_h(Density::Read.control())
        .when(tile.is_none(), |title| {
            title.child(kit::text(Type::Heading, colors().text, "Trackers"))
        })
        .children(back)
        .child(div().flex_1())
        .when(tile.is_none(), |title| {
            title.child(
                kit::IconButton::new("trackers-close", icons::CLOSE, "Close Trackers panel")
                    .on_click(kit::clicked(cx, |root| {
                        root.app.lookup.close();
                    })),
            )
        });
    let sides = if tile.is_some() { px(0.0) } else { M };
    let body = render_body(root, sides, window, cx);
    // Search takes the keyboard on the first visit or when the previous control is gone.
    let focus = root.pages.trackers.keyboard.resume.replace(false);
    let search = kit::TextField::search_for(
        "trackers-find",
        root.pages.trackers.find.clone(),
        "Find a tracker",
        "Find a tracker…",
        cx,
        |root, words| {
            root.pages.trackers.keyboard.last.take();
            words.clone_into(&mut root.pages.trackers.find);
            root.pages.trackers.start_at_top();
        },
    )
    .focus_selected(focus)
    .clearable("trackers-clear-find", "Clear tracker search");
    let search = kit::h_flex()
        .gap(XS)
        .child(div().min_w_0().flex_1().child(search))
        .child(
            kit::Button::quiet("trackers-lookup", "Lookup")
                .hint("Search Lookup (Ctrl+K)")
                .density(Density::Read)
                .on_click(kit::clicked(cx, |root| root.app.lookup.take_keyboard())),
        );
    kit::v_flex()
        .size_full()
        .when(tile.is_none(), |view| view.pt(M))
        .child(
            kit::v_flex()
                .gap(S)
                .when(tile.is_none(), |head| head.px(M))
                .pb(S)
                .when(
                    tile.is_none() || root.app.lookup.trackers_hold_something(),
                    |head| head.child(title),
                )
                .child(search),
        )
        .child(kit::rule())
        .child(div().flex_1().min_h_0().child(body))
        .into_any_element()
}

/// The view itself, without Lookup's title line and search: the empty state, a file that cannot
/// be read, or the trackers, then the message footer.
pub(crate) fn render_body(
    root: &mut SplatRoot,
    sides: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let footer = footer(root, window, cx);
    let trackers = &root.app.trackers;
    let setup = |button: kit::Button, window: &mut Window, cx: &mut Context<SplatRoot>| {
        let focus = kit::focus::own_stop(&ElementId::from("trackers-setup"), window, cx);
        if root.pages.trackers.keyboard.resume.replace(false) {
            window.focus(&focus, cx);
        }
        button.focus_handle(&focus)
    };
    let body = if root.app.campaigns.active_id().is_none() {
        let add = root.app.campaigns.all().is_empty();
        let label = if add {
            "Go to campaign setup"
        } else {
            root.app.campaigns.switcher_label()
        };
        let button = kit::Button::secondary("trackers-campaign", label.to_owned()).on_click(
            cx.listener(move |root, _, window, cx| {
                if !add {
                    kit::menu::open_popup("active-campaign", window, cx);
                } else {
                    root.app.lookup.close();
                    if root.app.content_page().is_none() {
                        root.app.campaigns.focus_add();
                        cx.notify();
                    } else {
                        root.add_campaign_in_settings(cx);
                    }
                }
            }),
        );
        div()
            .pt(S)
            .child(kit::empty_state(
                icons::BELL,
                "No campaign open",
                "Open a campaign to use its trackers.",
                Some(setup(button, window, cx)),
            ))
            .into_any_element()
    } else if !trackers.in_play() {
        // The one next step, as Rules and runs says it (`house_rule_step`).
        let step = house_rule_step(root.app.encounters.house_rule_notes());
        let (title, words) = step.words();
        let button = match step {
            HouseRuleStep::MakeNote => {
                kit::Button::secondary("trackers-make-rule", MAKE_HOUSE_RULE)
                    .blocked(root.app.encounters.make_house_rule_blocked())
                    .on_click(cx.listener(|root, _, _, cx| {
                        root.app.trackers.wants_house_rule_note = true;
                        cx.notify();
                    }))
            }
            HouseRuleStep::TurnOn => kit::Button::secondary("trackers-rules", RULES_ROUTE)
                .on_click(cx.listener(|root, _, _, cx| {
                    root.app.trackers.wants_rules = true;
                    cx.notify();
                })),
        };
        div()
            .pt(S)
            .child(kit::empty_state(
                icons::BELL,
                title,
                words,
                Some(setup(button, window, cx)),
            ))
            .into_any_element()
    } else {
        root.pages.trackers.hold.frame(&root.pages.trackers.scroll);
        body(root, window, cx)
    };
    let scroll = root.pages.trackers.scroll.clone();
    let room = root.pages.trackers.hold.room.get();
    kit::v_flex()
        .size_full()
        .child(div().flex_1().min_h_0().child({
            let content = div().px(sides).pb(S).child(body).child(kit::gap(room));
            // A footer draws its own line at the scroll's foot.
            if footer.is_empty() {
                kit::scroll::ruled_column("trackers-scroll", &scroll, content).into_any_element()
            } else {
                kit::scroll::scroll_column_with("trackers-scroll", &scroll, content)
                    .into_any_element()
            }
        }))
        .children(
            kit::panes::message_footer("trackers-scroll", footer).map(|footer| footer.px(sides)),
        )
        .into_any_element()
}

/// Both places that make a rule use the same result and Library source editor.
pub(crate) fn rule_press(
    root: &mut SplatRoot,
    active: &crate::persistence::Campaign,
    press: crate::design::outcome::Press<crate::encounters::FooterPress>,
    cx: &mut Context<SplatRoot>,
) {
    let SplatRoot { app, ctx, .. } = root;
    if let Some(id) = app
        .encounters
        .run_settings_press(ctx, active, &app.campaigns, press)
    {
        app.library
            .refresh_destination(&active.path, ctx, &app.campaigns);
        app.library.edit_copy(id);
        root.show_page(crate::Page::Library, cx);
    } else if app.encounters.has_made_rule() && app.page != crate::Page::Campaign {
        app.set_campaign_tab(crate::CampaignTab::RunSettings);
        root.show_page(crate::Page::Campaign, cx);
    }
    cx.notify();
}

/// The footer's messages (`view::messages`): why the last act recorded nothing, then the last
/// act with `Undo: <label>` and `Add to Timeline`, or `Added to the Timeline.` with `Undo add`.
fn footer(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let history = kit::messages::Footer::new("trackers-footer", window, cx);
    let lines = crate::trackers::view::messages(&history.frame, &root.app.trackers);
    let press = kit::messages::handler(cx, |root: &mut SplatRoot, press, _, cx| {
        if let Some(ticket) = &press.ticket {
            press_footer(root, AskedIn::Trackers, press.id, ticket);
            cx.notify();
        }
    });
    let mut footer = if root.app.page == crate::Page::Screen {
        super::screen::embedded_results(root, window, cx, history, lines, press)
    } else {
        let width = root.pages.trackers.scroll.bounds().size.width - M * 2.0;
        kit::messages::panel_lines(
            history,
            &root.pages.lookup.undo_scope(),
            lines,
            window,
            width,
            press,
        )
    };
    // Rules and runs already shows this ticket while the panel is beside that tab.
    if root.app.encounters.has_made_rule()
        && !(root.app.page == crate::Page::Campaign
            && root.app.campaign_tab() == crate::CampaignTab::RunSettings)
        && let Some(active) = root.app.campaigns.active_campaign()
    {
        let lines = root.app.encounters.made_rule_lines(&active);
        footer.extend(super::screen::embedded_results(
            root,
            window,
            cx,
            "trackers-made-rule",
            lines,
            kit::messages::handler(cx, move |root, press, _, cx| {
                rule_press(root, &active, press, cx);
            }),
        ));
    }
    footer
}

/// A fault as a message in its place (a page's placeholder, a banner, a row's fault).
fn fault_message(fault: &TrackerFault, small: bool) -> kit::Message {
    let message = kit::Message::new(fault_tone(fault), fault_words(fault).to_string());
    if small { message.small() } else { message }
}

fn body(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let trackers = &root.app.trackers;
    let jump = root.pages.trackers.jump.take();
    if let Some(error) = &trackers.unreadable {
        let fault = TrackerFault::LedgerUnreadable(error.clone());
        let mut message = fault_message(&fault, false).action(
            kit::Button::quiet("trackers-read-again", "Try again")
                .density(Density::Read)
                .on_click(kit::clicked(cx, |root| {
                    let asker = root.app.trackers.asker(AskedIn::Trackers);
                    root.app.trackers.read_again(asker);
                })),
        );
        if let Some(path) = trackers.ledger_path()
            && path.is_absolute()
        {
            message = message.action(kit::OpenFile::Show(path).link("trackers-show-file"));
        }
        return div().pt(S).child(message).into_any_element();
    }
    // A definition that cannot be read shows no value, never an old one.
    if let Some(error) = &trackers.rules.unreadable {
        let fault = TrackerFault::NotesUnreadable(error.clone());
        return div()
            .pt(S)
            .child(fault_message(&fault, false))
            .into_any_element();
    }
    let state = &mut root.pages.trackers;
    let laid = cached_layout(&mut state.laid, &root.app.trackers, window);
    let focus = root.app.trackers.take_focus_asking(&AskedIn::Trackers);
    let trackers = &root.app.trackers;
    let mut column = kit::v_flex().w_full();
    if trackers.due_incomplete() {
        column = column.child(div().pt(S).child(fault_message(
            &TrackerFault::Problem("Some notices may be missing. Check the rules below.".into()),
            true,
        )));
    }
    // A day count that is not known shows no day notice, never an old one, and says why.
    let banner = trackers.state.clock_not_read.clone();
    if let Some(why) = &banner {
        column = column.child(div().pt(S).child(fault_message(
            &TrackerFault::ClockNotRead(why.clone()),
            false,
        )));
    }
    // Only a field opened on Trackers is drawn here; one open in a tile stays the tile's.
    let controls = Controls {
        asking: trackers.asking(&AskedIn::Trackers),
        focus,
        asker: trackers.asker(AskedIn::Trackers),
        back: root.app.lookup.take_tracker_focus(),
        keyboard: &state.keyboard,
    };
    let query = state.find.trim().to_lowercase();
    let matches = |name: &str| query.is_empty() || name.to_lowercase().contains(&query);
    let due: Vec<_> = laid
        .due
        .iter()
        .filter(|row| {
            let parts = &row.parts;
            matches(&parts.short)
                || matches(&parts.words)
                || parts.other_results.iter().any(|words| matches(words))
                || parts.rolls.iter().any(|roll| {
                    matches(&roll.label)
                        || roll.results.iter().any(|words| matches(words))
                        || roll.progress.as_deref().is_some_and(matches)
                        || roll.for_names.as_deref().is_some_and(matches)
                })
        })
        .collect();
    if !due.is_empty() {
        column = column.child(
            kit::group_heading("Due", due.len(), banner.is_none())
                .when(banner.is_none(), |heading| heading.pt(S)),
        );
        for (at, row) in due.iter().enumerate() {
            if at > 0 {
                column = column.child(kit::rule().my(XS));
            }
            if let NoticeRef::Day { mark, .. } = &row.notice.id
                && let Some(&at) = laid.days.get(mark)
            {
                column = column.child(day_heading(
                    &trackers.rules.day_marks[at],
                    None,
                    &controls,
                    window,
                    cx,
                ));
            }
            let jump = jump.as_ref() == Some(&row.notice.id);
            column = column.child(due_row(trackers, row, jump, &state.keyboard, window, cx));
        }
    }
    // A tracker or action match shows the whole group. Otherwise retain just
    // matching instances with their parent, even under a folded heading.
    let (pinned, more): (Vec<_>, Vec<_>) = laid
        .trackers
        .iter()
        .filter_map(|tracker| {
            let all = matches(&tracker.name) || tracker.actions.iter().any(|a| matches(&a.label));
            if all {
                Some((tracker, ""))
            } else if tracker.lines.iter().any(|line| matches(&line.name)) {
                Some((tracker, query.as_str()))
            } else {
                None
            }
        })
        .partition(|(tracker, _)| tracker.pin);
    let fold = !pinned.is_empty() && !more.is_empty() && query.is_empty();
    if fold {
        let first = laid.due.is_empty() && banner.is_none();
        column = column
            .child(kit::group_heading("Pinned", 0, first).when(first, |heading| heading.pt(S)));
    }
    let due_keys: HashSet<_> = laid.due.iter().map(|row| row.notice.key.as_str()).collect();
    let scheduled: Vec<_> = trackers
        .rules
        .day_marks
        .iter()
        .filter_map(|day| {
            let mark = day.def.as_ref().ok()?;
            (matches(mark.title()) && !due_keys.contains(day.key.as_str())).then(|| {
                let (group, status) = if let (Some(at), Some(result)) =
                    (mark.at, trackers.state.finished_days.get(&day.key))
                {
                    ("Finished", Some(format!("Day {at} · {result}")))
                } else if let Some(next) = trackers.next_day(day) {
                    ("Coming up", Some(format!("Next on Day {next}")))
                } else {
                    ("Day marks", None)
                };
                (day, group, status)
            })
        })
        .collect();
    if pinned.is_empty()
        && more.is_empty()
        && due.is_empty()
        && scheduled.is_empty()
        && !query.is_empty()
    {
        column = column.child(kit::secondary_text(crate::design::no_matches("trackers")).pt(S));
    }
    let (hold, scroll) = (state.hold.clone(), state.scroll.clone());
    column = column.child(
        kit::gap(px(0.0)).child(kit::on_prepaint(move |bounds, window, _| {
            hold.seen(bounds.top(), &scroll, window);
        })),
    );
    for (tracker, filter) in pinned {
        column = column.child(tracker_lines(laid, tracker, filter, &controls, window, cx));
    }
    if fold {
        let open = !state.more_folded;
        let id = ElementId::from("trackers-more");
        let focus = state.keyboard.control(&id, window, cx);
        column = column.child(focused_heading(
            id,
            "More trackers",
            more.len(),
            open,
            Some(focus),
            cx.listener(|root, _, _, cx| {
                root.pages.trackers.more_folded = !root.pages.trackers.more_folded;
                cx.notify();
            }),
        ));
    }
    if !fold || !state.more_folded {
        for (tracker, filter) in more {
            column = column.child(tracker_lines(laid, tracker, filter, &controls, window, cx));
        }
    }
    if query.is_empty()
        && laid.trackers.is_empty()
        && laid.due.is_empty()
        && banner.is_none()
        && !trackers.due_incomplete()
    {
        column = column.child(kit::body_text("Nothing is due"));
    }
    for heading in ["Coming up", "Finished", "Day marks"] {
        let mut group = scheduled
            .iter()
            .filter(|(_, label, _)| *label == heading)
            .peekable();
        if group.peek().is_some() {
            column = column.child(kit::group_heading(heading, 0, false));
        }
        for (day, _, status) in group {
            column = column.child(day_heading(day, status.clone(), &controls, window, cx));
        }
    }
    for (note, name) in &trackers.rules.empty_notes {
        let note = *note;
        column = column.child(
            kit::v_flex()
                .pt(S)
                .items_start()
                .child(kit::body_text(format!(
                    "{name} has no trackers or day marks."
                )))
                .child(kit::button::line([open_note("empty", note, None, cx)])),
        );
    }
    // Each bad definition already has its own line beside its name.
    for (at, (note, problem)) in trackers
        .problems()
        .iter()
        .filter(|problem| !laid.inline.contains(*problem))
        .enumerate()
    {
        let mut message = fault_message(&TrackerFault::Problem(problem.clone()), true);
        if let Some(note) = *note
            && trackers.rules.trackers.iter().any(|t| t.note == note)
        {
            message = message.action(open_note(&format!("problem-{at}"), note, None, cx));
        }
        column = column.child(div().pt(XS).child(message));
    }
    column.into_any_element()
}

/// A folded section's heading (`design::section_with_id`): its caret, its title and
/// its count; a press opens or closes it.
fn focused_heading(
    id: ElementId,
    title: &str,
    count: usize,
    open: bool,
    focus: Option<gpui::FocusHandle>,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let c = colors();
    let heading = kit::fold::compact_header(
        id.clone(),
        title.to_owned().into(),
        open,
        kit::text::group_label(title.to_owned(), count),
    )
    .mt(L)
    .min_h(Density::Read.control())
    .cursor_pointer()
    .hover(|s| s.bg(c.hover))
    .on_click(on_click);
    kit::focus::stop(heading, id, focus, kit::focus::Ring::Border)
}

/// One Due row: its words, its rolls with why each is blocked, the rolls' results, a check for
/// each proposed change, then `Done` and the row's menu (`Dismiss`, `Dismiss all`) at its end.
fn due_row(
    trackers: &Trackers,
    row: &DueRow,
    jump: bool,
    keyboard: &TrackerKeyboard,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    // Each press carries the owner the row was drawn for (`trackers::view::Asker`).
    let asker = trackers.asker(AskedIn::Trackers);
    let parts = &row.parts;
    // By the notice, not the row's place: a control keeps its id (and its focus) when a row
    // above it goes.
    let notice = match &row.notice.id {
        NoticeRef::Value { change, at } => format!("{change}-{at}"),
        NoticeRef::Day { mark, day } => format!("{mark}-day-{day}"),
    };
    let id = |part: &str| ElementId::Name(format!("trackers-due-{notice}-{part}").into());
    // Give each control its own stable handle. A blocked roll is still a Tab stop for its
    // reason, but a jump skips it.
    let first = parts.rolls.iter().position(|roll| roll.blocked.is_none());
    let mut handle = |id: &ElementId, chosen: bool, cx: &mut gpui::App| {
        let focus = keyboard.control(id, window, cx);
        // A notice can be taller than its tile. Reveal the chosen control itself.
        let reveal = (jump && chosen).then(|| {
            window.focus(&focus, cx);
            kit::reveal::Align::Least
        });
        (focus, reveal)
    };
    let done = id("done");
    let (done_focus, reveal) = handle(&done, first.is_none() && parts.checks.is_empty(), cx);
    let finish = {
        let (done_notice, ticks, done_by) =
            (row.notice.clone(), parts.ticks.clone(), asker.clone());
        let done = kit::Button::quiet(done, parts.finish.clone())
            .focus_handle(&done_focus)
            .name(parts.done_name.clone())
            .density(Density::Read)
            .on_click(kit::clicked(cx, move |root| {
                root.app
                    .trackers
                    .press_done(&done_notice, &ticks, done_by.clone());
            }));
        let (dismiss_notice, dismissed_by) = (row.notice.clone(), asker.clone());
        let mut menu = kit::MenuButton::more(id("menu"), id("more"), &parts.short);
        if !parts.checks.is_empty() {
            menu = menu.item(
                kit::MenuItem::new("Dismiss")
                    .detail("End this notice and apply no change.")
                    .on_click(kit::clicked(cx, move |root| {
                        root.app
                            .trackers
                            .press_dismiss(&dismiss_notice, dismissed_by.clone());
                    })),
            );
        }
        if let Some(label) = &parts.dismiss_series {
            let (all, all_by) = (row.notice.clone(), asker.clone());
            menu = menu.item(kit::MenuItem::new(label.clone()).on_click(kit::clicked(
                cx,
                move |root| {
                    root.app
                        .trackers
                        .press_in_view(Act::DismissAll(all.clone()), all_by.clone());
                },
            )));
        }
        kit::flex_row()
            .flex_none()
            .items_center()
            .gap(XS)
            .child(done)
            .when(
                !parts.checks.is_empty() || parts.dismiss_series.is_some(),
                |finish| finish.child(menu),
            )
            .children(reveal.map(kit::reveal::reveal))
    };
    let words = kit::body_text(parts.under_heading.as_ref().unwrap_or(&parts.words).clone());
    let plain = parts.rolls.is_empty() && parts.checks.is_empty() && parts.other_results.is_empty();
    let mut block = kit::v_flex().gap(XS).pb(XS);
    if plain {
        return block.child(
            kit::flex_row()
                .items_end()
                .gap(S)
                .child(words.flex_1().min_w_0().pb(XS))
                .child(finish),
        );
    }
    block = block.child(words);
    let results = |lines: &[String]| {
        kit::v_flex()
            .pl(L)
            .children(lines.iter().cloned().map(kit::body_text))
    };
    for (slot, roll) in parts.rolls.iter().enumerate() {
        let roll_id = id(&format!("roll-{slot}"));
        let (focus, reveal) = handle(&roll_id, first == Some(slot), cx);
        let typed = roll.target.typed(trackers);
        let submit = |automatic| {
            let (notice, target, by) = (row.notice.clone(), roll.target.clone(), asker.clone());
            move |root: &mut SplatRoot| {
                target.submit(&mut root.app.trackers, &notice, &by, automatic)
            }
        };
        let label = kit::field::roll_label(typed, &roll.label);
        let button = kit::Button::quiet(roll_id, label)
            .focus_handle(&focus)
            .fit()
            .icon(icons::DICE)
            .density(Density::Read)
            .blocked(roll.blocked)
            .on_click(kit::clicked(cx, submit(true)));
        let mut controls = kit::button::inset_toolbar(button)
            .flex_wrap()
            .children(reveal.map(kit::reveal::reveal));
        if let Some(reason) = roll.blocked {
            controls = controls.child(kit::secondary_text(reason));
        } else {
            let edit = roll.target.clone();
            let cancel = edit.clone();
            let label = roll.label.strip_prefix("Roll ").unwrap_or(&roll.label);
            controls = controls.child(
                kit::field::roll(
                    id(&format!("enter-{}", roll.target.table)),
                    typed.to_owned(),
                    label,
                )
                .on_change(kit::on_edit(cx, move |root, words: &str| {
                    edit.edit(&mut root.app.trackers, words);
                }))
                .on_escape(act(cx, move |root| cancel.edit(&mut root.app.trackers, "")))
                .on_enter(act(cx, submit(false))),
            );
        }
        block = block.child(controls).children(
            roll.target
                .warning(trackers)
                .map(|why| kit::Message::new(crate::design::Tone::Warning, why).small()),
        );
        if let Some(progress) = &roll.progress {
            block = block.child(kit::secondary_text(progress.clone()));
        }
        if let Some(names) = &roll.for_names {
            block = block.child(kit::secondary_text(names.clone()));
        }
        if !roll.results.is_empty() {
            block = block.child(results(&roll.results));
        }
    }
    if !parts.other_results.is_empty() {
        block = block.child(results(&parts.other_results));
    }
    for (slot, (words, tick)) in parts.checks.iter().zip(&parts.ticks).enumerate() {
        let on = trackers.ticked(tick);
        let tick = tick.clone();
        let check = id(&format!("check-{slot}"));
        let (focus, reveal) = handle(&check, first.is_none() && slot == 0, cx);
        let checkbox = kit::Checkbox::new(check, words.clone(), on)
            .focus_handle(&focus)
            .on_click(kit::clicked(cx, move |root| {
                let on = root.app.trackers.ticked(&tick);
                root.app.trackers.set_ticked(&tick, !on);
            }));
        block = block.child(kit::reveal::revealed(checkbox, reveal));
    }
    block.child(kit::flex_row().justify_end().child(finish))
}

struct Controls<'a> {
    asking: Option<AskingView<'a>>,
    focus: bool,
    asker: Asker,
    back: Option<(uuid::Uuid, String)>,
    keyboard: &'a TrackerKeyboard,
}

/// A reminder keeps the same name and History target when it moves to Due.
fn day_heading(
    day: &crate::trackers::Dated,
    status: Option<String>,
    controls: &Controls<'_>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let name = day
        .def
        .as_ref()
        .map_or(day.key.as_str(), |mark| mark.title());
    let (note, key) = (day.note, day.key.clone());
    let id = ElementId::Name(format!("trackers-history-{note}-{key}").into());
    let handle = controls.keyboard.control(&id, window, cx);
    let back = controls
        .back
        .as_ref()
        .is_some_and(|(owner, member)| *owner == note && member == &key);
    if back {
        window.focus(&handle, cx);
    }
    kit::h_flex()
        .gap(S)
        .child(
            kit::v_flex()
                .flex_1()
                .min_w_0()
                .child(kit::text(Type::Strong, colors().text, name.to_owned()))
                .children(status.map(kit::secondary_text)),
        )
        .child(history_button(id, name, &handle, note, key, cx))
        .children(back.then(|| kit::reveal::reveal(kit::reveal::Align::Top)))
}

fn history_button(
    id: ElementId,
    name: &str,
    handle: &gpui::FocusHandle,
    note: uuid::Uuid,
    member: String,
    cx: &Context<SplatRoot>,
) -> kit::Button {
    let label = format!("History of {name}");
    kit::Button::quiet(id, "")
        .icon(icons::TRACKER_HISTORY)
        .density(Density::Read)
        .name(label.clone())
        .hint(label)
        .track(handle)
        .on_click(kit::clicked(cx, move |root| {
            root.app.lookup.open_tracker_history(note, member.clone());
        }))
}

fn open_note(
    id: &str,
    note: uuid::Uuid,
    member: Option<String>,
    cx: &Context<SplatRoot>,
) -> kit::Button {
    kit::Button::quiet(
        ElementId::Name(format!("trackers-note-{note}-{id}").into()),
        "Open note",
    )
    .density(Density::Read)
    .on_click(kit::clicked(cx, move |root| match &member {
        Some(key) => root.app.lookup.open_tracker_history(note, key.clone()),
        None => root.app.lookup.open_id(note),
    }))
}

/// One name and value above each group of quick actions, also for an instance under a title.
fn tracker_lines(
    laid: &Laid,
    tracker: &TrackerView,
    filter: &str,
    controls: &Controls<'_>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let asker = &controls.asker;
    if let Some(fault) = &tracker.fault {
        return kit::v_flex()
            .pb(S)
            .child(kit::text(Type::Strong, c.text, tracker.name.clone()))
            .child(
                fault_message(&TrackerFault::Problem(fault.clone()), true).action(open_note(
                    &tracker.key,
                    tracker.note,
                    Some(tracker.key.clone()),
                    cx,
                )),
            );
    }
    let indent = if tracker.grouped { L } else { px(0.0) };
    let (note, member) = (tracker.note, tracker.key.clone());
    let history_id = ElementId::Name(format!("trackers-history-{note}-{member}").into());
    let handle = controls.keyboard.control(&history_id, window, cx);
    let back = controls
        .back
        .as_ref()
        .is_some_and(|(id, key)| *id == note && *key == member);
    if back {
        window.focus(&handle, cx);
    }
    let history = history_button(history_id, &tracker.name, &handle, note, member, cx);
    let history_width = history.width(window);
    let mut history = Some(div().flex_none().child(history));
    // Return to the entire row. The field is taller than its History control,
    // so anchoring the icon alone would scroll again when the value opens.
    let mut reveal = back.then(|| kit::reveal::reveal(kit::reveal::Align::Top));
    let mut block = kit::v_flex().pb(S);
    if tracker.grouped {
        block = block.child(
            kit::h_flex()
                .gap(S)
                .min_h(Density::Read.control())
                .child(
                    kit::text(Type::Strong, c.text, tracker.name.clone())
                        .flex_1()
                        .min_w_0(),
                )
                .children(history.take())
                .children(reveal.take()),
        );
    }
    for words in &tracker.lines {
        if !filter.is_empty() && !words.name.to_lowercase().contains(filter) {
            continue;
        }
        let key = &tracker.key;
        let name = kit::text(Type::Strong, c.text, words.name.clone())
            .flex_1()
            .min_w_0();
        // The value is a button: a press opens its field in its place, with the value in it.
        // A line that `per` names twice draws the field once, on its first line.
        let this_line = TrackerLine {
            tracker: tracker.key.clone(),
            line: words.instance.clone(),
        };
        let value_id = ElementId::Name(
            format!(
                "trackers-value-{key}-{}-{}",
                words.instance.as_deref().unwrap_or(""),
                words.twin
            )
            .into(),
        );
        let asking = controls.asking.filter(|_| words.twin == 0);
        let setting =
            asking.filter(|ask| matches!(ask.asked, Asked::Value(line) if line == &this_line));
        // The same group can have a value in more than one tracker.
        let value_name = if tracker.grouped {
            format!("{SET_VALUE}: {} · {}", tracker.name, words.name)
        } else {
            format!("{SET_VALUE}: {}", words.name)
        };
        let value_width = measure::amount_width(window);
        let value: AnyElement = if let Some(ask) = setting {
            let field = number_field(value_id, ask, controls.focus, cx)
                .placeholder(SET_VALUE)
                .name(value_name);
            number_slot(window, field, value_width, controls.focus).into_any_element()
        } else {
            let (number, by) = (words.number, asker.clone());
            let description = words
                .goal
                .map_or_else(|| number.to_string(), |goal| format!("{number} / {goal}"));
            let button = kit::h_flex()
                .id(value_id.clone())
                .flex_none()
                .h(CONTROL_HEIGHT)
                .min_w(value_width)
                .justify_end()
                .px(XS - FOCUS_WIDTH)
                .border(FOCUS_WIDTH)
                .border_color(gpui::transparent_black())
                .rounded(RADIUS_CONTROL)
                .cursor_pointer()
                .hover(|button| button.bg(c.hover))
                .aria_description(description.clone())
                .tooltip(kit::tooltip::tip(
                    format!("{value_name} · {description}").into(),
                ))
                .child(kit::text(Type::Numeral, c.text, number.to_string()))
                .child(div().w(laid.goal).when_some(words.goal, |slot, goal| {
                    slot.pl(XS).child(kit::secondary_text(format!("/ {goal}")))
                }))
                .child(kit::icon(icons::EDIT, Type::Body, c.muted).ml(XS))
                .on_click(kit::clicked(cx, move |root| {
                    root.app
                        .trackers
                        .ask_value(this_line.clone(), number, by.clone());
                }));
            let button = kit::named_target(button, gpui::Role::Button, value_name);
            let button = kit::target(button, kit::button::element_name(&value_id));
            let focus = controls.keyboard.control(&value_id, window, cx);
            kit::focus::stop(button, value_id, Some(focus), kit::focus::Ring::Edge)
                .into_any_element()
        };
        let actions = words.actions.iter().map(|(at, action, effects)| {
            // A line that `per` names twice draws the field once, on its first line.
            let here = asking.filter(|ask| ask.asked.amount() == Some(action));
            let id = ElementId::Name(
                format!(
                    "trackers-action-{key}-{}-{}-{at}",
                    words.instance.as_deref().unwrap_or(""),
                    words.twin
                )
                .into(),
            );
            let shown = &tracker.actions[*at];
            let width = shown.width;
            if let Some(ask) = here {
                let field = number_field(id, ask, controls.focus, cx);
                return amount_in_place(
                    window,
                    &action.label,
                    field,
                    width,
                    ask.invalid,
                    controls.focus,
                );
            }
            let by = asker.clone();
            let action = action.clone();
            // Keep keyboard focus with the action if an edit reorders the buttons.
            let focus_id =
                ElementId::Name(format!("trackers-quick-{note}-{}-{action:?}", words.twin).into());
            let handle = controls.keyboard.control(&focus_id, window, cx);
            let button = kit::Button::secondary(id, shown.label.clone())
                .track(&handle)
                .name(action.button_words(shown.marked, shown.asks))
                .density(Density::Read)
                .on_click(kit::clicked(cx, move |root| {
                    root.pages.trackers.hold.press();
                    root.app.trackers.press_quick(&action, by.clone());
                }));
            let button = match effects {
                Some(words) => button.hint(words.clone()),
                None => button,
            };
            quick_button(button, Some(width))
        });
        let row = kit::h_flex()
            .gap(S)
            .pl(indent)
            .min_h(Density::Read.control())
            .child(name)
            .child(value)
            .children(history.take())
            .when(tracker.grouped, |row| {
                row.child(div().flex_none().w(history_width))
            })
            .children(reveal.take());
        block = block
            .child(row)
            .children(setting.filter(|ask| ask.invalid).map(|_| number_help()));
        if !words.actions.is_empty() {
            block = block.child(
                kit::wrapping_row()
                    .items_start()
                    .pl(indent)
                    .pb(XS)
                    .gap_x(S)
                    .gap_y(XS)
                    .children(actions),
            );
        }
        if let Some(fault) = &words.fault {
            block = block.child(div().pl(indent).child(fault_message(fault, true)));
        }
    }
    block
}

/// The value and amount fields share the same edit, confirmation and cancellation.
fn number_field(
    id: ElementId,
    ask: AskingView<'_>,
    focus: bool,
    cx: &Context<SplatRoot>,
) -> kit::TextField {
    let amount = ask.asked.amount().is_some();
    kit::TextField::new(id, ask.typed.to_owned())
        .focus(focus && amount)
        .focus_selected(focus && !amount)
        .on_change(kit::on_edit(cx, |root, words: &str| {
            root.app.trackers.set_typed(&AskedIn::Trackers, words);
        }))
        .on_enter(act(cx, move |root| {
            root.app.trackers.end_asking(&AskedIn::Trackers, true);
            if amount && root.app.trackers.pressed() {
                root.pages.trackers.hold.press();
            }
        }))
        .on_escape(act(cx, cancel_number))
        .on_blur(act(cx, |root| {
            root.app.trackers.blur_asking(&AskedIn::Trackers)
        }))
}

fn cancel_number(root: &mut SplatRoot) {
    root.app.trackers.end_asking(&AskedIn::Trackers, false);
}

/// A handler with no event (a field's Enter, Escape or focus lost) that changes the root, then
/// draws again.
pub(crate) fn act(
    cx: &Context<SplatRoot>,
    change: impl Fn(&mut SplatRoot) + 'static,
) -> impl Fn(&mut Window, &mut gpui::App) + 'static {
    let root = cx.entity().downgrade();
    move |_, cx| {
        let _ = root.update(cx, |root, cx| {
            change(root);
            cx.notify();
        });
    }
}

/// The history of a house rule note in its reader (World's hook): see `history::render`.
#[allow(unused_imports, reason = "World’s reader calls these")]
pub(crate) use history::{footer as history_footer, render as render_history};
