//! The live run's header: the round and whose
//! turn it is, `Add to fight` and `Next turn`; under them the notice line (what sync needs, the
//! next turn, the turn's reminders, a sheet's changes) and Undo.
use super::{measure, on_run};
use crate::encounter_run::{NOBODY_PRESENT, Panel, Run};
use crate::gui::kit::WithTooltip;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, Pixels, StatefulInteractiveElement,
    Styled, Window, div, px,
};
use theme::{Density, Type, TypeExt, colors};

/// What sync needs from the DM, on the notice line: the icon, the words and their colour.
enum Review {
    Conflict,
    Error,
}

struct SyncAlert {
    review: Option<Review>,
    connect: Option<&'static str>,
    icon: &'static str,
    /// The words shown: the whole words, or with a long name shortened to the line's room.
    words: String,
    /// The whole words: the hover and the accessible name.
    full: String,
    color: gpui::Hsla,
}

/// `fitted` (whole words then `…`) cut to its letters when even its first word does not fit
/// in `room`: letters then `…`, at least three letters (the design system's cut name).
fn cut_letters(fitted: &str, room: Pixels, small: impl Fn(&str) -> Pixels) -> String {
    if small(fitted) <= room {
        return fitted.to_owned();
    }
    let letters: Vec<char> = fitted.trim_end_matches('…').chars().collect();
    let mut keep = letters.len();
    while keep > 3 {
        let cut: String = letters[..keep].iter().collect::<String>();
        let cut = format!("{}…", cut.trim_end());
        if small(&cut) <= room {
            return cut;
        }
        keep -= 1;
    }
    format!(
        "{}…",
        letters[..keep.min(letters.len())]
            .iter()
            .collect::<String>()
    )
}

/// `name` cut to its first letters with its last word (a copy letter or number) kept:
/// `Brannochv… A`, at least three letters.
fn cut_with_suffix(name: &str, room: Pixels, small: impl Fn(&str) -> Pixels) -> String {
    let (head, last) = name.rsplit_once(' ').unwrap_or((name, ""));
    let suffix = if last.is_empty() {
        String::new()
    } else {
        format!(" {last}")
    };
    let letters: Vec<char> = head.chars().collect();
    let form = |keep: usize| {
        let cut: String = letters[..keep].iter().collect();
        format!("{}…{suffix}", cut.trim_end())
    };
    let mut keep = letters.len();
    while keep > 3 && small(&form(keep)) > room {
        keep -= 1;
    }
    form(keep.min(letters.len()))
}

const CONNECT: &str = "Connect D&D Beyond";

fn connect_button(words: &'static str) -> kit::Button {
    let button = kit::Button::quiet("run-connect-to-sync", words).density(Density::Read);
    if words == CONNECT {
        button
    } else {
        button.name(CONNECT).hint(CONNECT)
    }
}

/// The parts of sync_status beside its words. Only a review link has side padding.
fn sync_extras(window: &Window, icon: &str, review: bool, connect: Option<&'static str>) -> Pixels {
    let mut width = kit::measure::icon_width(window, Type::Small, icon) + theme::XS;
    if review {
        width += theme::XS * 2.;
    }
    if let Some(words) = connect {
        // The spacer and a gap on each side.
        width += theme::XS * 3. + connect_button(words).width(window);
    }
    width
}

fn recording_width(window: &Window, with_separator: bool) -> Pixels {
    let mut width = kit::measure::icon_width(window, Type::Small, icons::WARN)
        + theme::XS
        + measure::width(window, Type::Small, "Recording silence");
    if with_separator {
        width += measure::width(window, Type::Small, "·") + theme::XS * 2.;
    }
    width
}

pub(super) fn reminder_button(words: &str) -> kit::Button {
    reminder_trigger("run-turn-reminders", words)
}

fn reminder_trigger(id: impl Into<gpui::ElementId>, words: &str) -> kit::Button {
    kit::Button::quiet(id, words.to_owned())
        .density(Density::Read)
        .icon(icons::PIN)
}

pub(crate) fn turn_reminder(
    id: impl Into<gpui::ElementId>,
    (words, count, full): (String, String, String),
    room: Pixels,
    window: &Window,
) -> impl IntoElement {
    let id = id.into();
    let words = if reminder_button(&words).width(window) <= room {
        words
    } else if count == "1" {
        "1 reminder".into()
    } else {
        format!("{count} reminders")
    };
    reminder_popup(
        gpui::ElementId::NamedChild(std::sync::Arc::new(id.clone()), "details".into()),
        reminder_trigger(id, &words),
        full,
    )
}

fn reminder_popup(
    id: impl Into<gpui::ElementId>,
    button: kit::Button,
    full: String,
) -> kit::Popover {
    kit::Popover::new(
        id,
        button.name(full.clone()).hint(full.clone()),
        div()
            .w(theme::PANEL_MIN_WIDTH)
            .p(theme::S)
            .child(kit::body_text(full)),
    )
}

/// Only the live header shares the sync line with Undo, Redo and recording.
fn live_sync_alert(
    run: &Run,
    width: Pixels,
    reserved: Pixels,
    window: &Window,
) -> Option<SyncAlert> {
    let undo = if run.step_count() == 0 {
        empty_undo_min_width(run, window)
    } else {
        undo_width(window, "Undo", None)
    };
    let mut room = width - undo - redo_width(window) - theme::L - reserved;
    if run.recording_notice.is_some() && run.strip().conflict.is_none() {
        room -= recording_width(window, true);
    }
    sync_alert(run, room, window)
}

/// The sync alert the notice line shows, if any, by its order of importance.
fn sync_alert(run: &Run, width: Pixels, window: &Window) -> Option<SyncAlert> {
    let c = colors();
    let strip = run.strip();
    let party_sync_off = run.party_sync_off();
    let offline = run
        .account_status
        .map_or(c.connection.offline, |status| theme::color(status.color));
    let connect =
        (strip.sync_stopped || (run.sync_needs_sign_in() && !party_sync_off)).then_some(CONNECT);
    let small = |words: &str| measure::width(window, Type::Small, words);
    let room = |icon, review| width - sync_extras(window, icon, review, connect);
    let named = |review, icon: &'static str, prefix: &str, name: &str, color| {
        let full = format!("{prefix}{name}");
        // Keep the sync action whole and give the participant’s name the remaining space.
        let connect = connect.map(|words| {
            if small(&full) <= room(icon, true) {
                words
            } else {
                "Connect"
            }
        });
        let room = width - sync_extras(window, icon, true, connect);
        let words = if small(&full) <= room {
            full.clone()
        } else {
            let left = room - small(prefix);
            let fitted = measure::fit_name(window, Type::Small, name, left);
            // A form that kept only the copy letter or number (`… A`) lost the name: its
            // letters come first, then `…` and that suffix, at least three of them.
            let shown = if fitted.starts_with('…') {
                cut_with_suffix(name, left, small)
            } else {
                cut_letters(&fitted, left, small)
            };
            format!("{prefix}{shown}")
        };
        Some(SyncAlert {
            connect,
            review: Some(review),
            icon,
            words,
            full,
            color,
        })
    };
    let alert = |icon, words: String, color| {
        Some(SyncAlert {
            connect,
            review: None,
            icon,
            full: words.clone(),
            words,
            color,
        })
    };
    if let Some(name) = &strip.conflict {
        named(
            Review::Conflict,
            icons::WARN,
            "Sync conflict: ",
            name,
            c.sync.conflict,
        )
    } else if strip.sync_stopped {
        alert(
            icons::OFFLINE,
            if room(icons::OFFLINE, false) < small("Signed out of D&D Beyond") {
                "Signed out"
            } else {
                "Signed out of D&D Beyond"
            }
            .into(),
            offline,
        )
    } else if run.sync_needs_sign_in() && !party_sync_off {
        alert(
            icons::OFFLINE,
            if room(icons::OFFLINE, false) < small("Sync on · Not connected") {
                "Sync offline"
            } else {
                "Sync on · Not connected"
            }
            .into(),
            offline,
        )
    } else if !strip.unsent.is_empty() {
        alert(
            icons::WARN,
            "Changes kept in Splat, not sent".into(),
            c.result.warning,
        )
    } else if let Some(name) = &strip.sync_error {
        named(
            Review::Error,
            icons::ERROR,
            "Sync error: ",
            name,
            c.result.error,
        )
    } else {
        None
    }
}

pub(super) fn setup_sync(
    run: &Run,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::Div> {
    let alert = sync_alert(run, width, window)?;
    Some(sync_status(&alert, cx))
}

fn sync_status(alert: &SyncAlert, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let mut left = kit::h_flex().gap(theme::XS);
    if let Some(review) = &alert.review {
        let (id, action): (&str, super::OnClick) = match review {
            Review::Conflict => (
                "run-review-conflict",
                Box::new(kit::clicked(cx, |root| super::review_conflict(root, None))),
            ),
            Review::Error => (
                "run-review-sync-error",
                Box::new(kit::clicked(cx, super::review_error)),
            ),
        };
        // Whole on its line, as the sync alert: its words are already fitted to the room.
        left = left.child(
            div().flex_none().whitespace_nowrap().child(
                kit::status_link(
                    id,
                    kit::Status::new(alert.icon, alert.words.clone(), alert.color),
                )
                .hint(alert.full.clone())
                .on_click(action),
            ),
        );
    } else {
        // A state notice stays whole on its line: the reminders give way to it, and Undo
        // shortens first (`undo_room`).
        left = left.child(kit::target(
            div()
                .id("run-sync-alert")
                .flex_none()
                .whitespace_nowrap()
                .role(gpui::Role::Label)
                .aria_label(alert.full.clone())
                .child(kit::status(&kit::Status::new(
                    alert.icon,
                    alert.words.clone(),
                    alert.color,
                )))
                .with_tooltip(alert.full.clone()),
            alert.words.clone(),
        ));
    }
    if let Some(words) = alert.connect {
        left = left
            .child(kit::gap(px(0.0)).w(theme::XS))
            .child(connect_button(words).on_click(on_run(cx, |run| run.page.request_sign_in())));
    }
    left
}

/// The turn heading's one fitted candidate (`turn_heading::fit`, ruling R22): the name's
/// words and size, and whether `Next turn` shows its key letter.
struct Fitted {
    name: String,
    size: Pixels,
    letter: bool,
}

/// Which words of the name a candidate shows.
#[derive(Clone, Copy, PartialEq)]
enum Words {
    /// `Iselle Marrowwind’s turn`, from the largest size down to the least.
    Turn,
    /// `Iselle Marrowwind`, from the largest size down to the least.
    Name,
    /// Whole words at the least size, then `…` (`Ember Cultist… 12`).
    Short,
    /// The first word's letters that fit, then `…` and the copy mark.
    Letters,
}

/// The gap between the heading's parts.
const GAP: Pixels = px(16.0);

fn next_button(letter: bool) -> kit::Button {
    let button = kit::Button::primary("run-next-turn", "Next turn")
        .icon(icons::NEXT)
        .density(Density::Glance);
    if letter { button.key("N") } else { button }
}

/// Choose the heading's candidate in R22's order: the suffix gives way first, then the key
/// letter, then the name's size, then its words. The letter may show only while every roster
/// name fits whole beside it at the least size, so it never comes and goes with the turn.
fn fit_turn(
    run: &Run,
    name: &str,
    width: Pixels,
    scale: theme::RunScale,
    window: &Window,
) -> Fitted {
    let turn = px(scale.hp);
    let least = px((scale.name + f32::from(theme::HAIRLINE_WIDTH)).min(scale.hp));
    let keys_work = !run.page.lookup_open();
    let next_width = |letter| next_button(letter).width(window);
    let round_width = measure::width_at(
        window,
        Type::Round,
        Some(turn),
        &format!("Round {}", run.state().round.max(1)),
    );
    let room =
        |letter: bool| width - next_width(letter) - GAP - round_width - GAP - theme::HAIRLINE_WIDTH;
    let at = |size: Pixels, words: &str| measure::width_at(window, Type::Title, Some(size), words);
    // The largest size from `turn` down to `least` at which the whole text is inside `room`.
    let scaled = |text: &str, room: Pixels| -> Option<(String, Pixels)> {
        let mut size = turn;
        while size > least {
            if at(size, text) <= room {
                return Some((text.to_owned(), size));
            }
            size -= px(0.25);
        }
        (at(least, text) <= room).then(|| (text.to_owned(), least))
    };
    // The letter shows only while every roster name fits at the least size beside it; the
    // round counts as three of its widest digits, so 9 → 10 changes nothing.
    let roster_fits = {
        let widest = ('0'..='9')
            .map(|digit| measure::width_at(window, Type::Round, Some(turn), &digit.to_string()))
            .fold(px(0.0), Pixels::max);
        let allowance = measure::width_at(window, Type::Round, Some(turn), "Round ") + widest * 3.0;
        let room = room(true) + round_width - round_width.max(allowance);
        run.state()
            .participants
            .iter()
            .all(|p| at(least, &p.shown_name()) <= room)
    };
    let full = if name.contains(" · ") {
        name.to_owned()
    } else {
        format!("{name}\u{2019}s turn")
    };
    let order: [(Words, bool, Option<bool>); 6] = [
        (Words::Turn, true, Some(true)),
        (Words::Name, true, Some(true)),
        (Words::Turn, false, Some(false)),
        (Words::Name, false, None),
        (Words::Short, false, None),
        (Words::Letters, false, None),
    ];
    for (words, letter, keys) in order {
        if keys.is_some_and(|keys| keys != keys_work) || (letter && !roster_fits) {
            continue;
        }
        let room = room(letter);
        let chosen = match words {
            Words::Turn => scaled(&full, room),
            Words::Name => scaled(name, room),
            Words::Short => Some(crate::design::turn_heading::whole_words_name_by(
                name,
                f32::from(room),
                |words| f32::from(at(least, words)),
            ))
            .filter(|short| !short.starts_with('…') && at(least, short) <= room)
            .map(|short| (short, least)),
            Words::Letters => {
                measure::letters(name, |cut| at(least, cut) <= room).map(|cut| (cut, least))
            }
        };
        if let Some((name, size)) = chosen {
            return Fitted { name, size, letter };
        }
    }
    // No candidate fits: one letter and the copy mark, clipped to its room.
    Fitted {
        name: measure::letters(name, |cut| {
            cut.chars().take_while(|c| *c != '…').count() <= 1
        })
        .unwrap_or_default(),
        size: least,
        letter: false,
    }
}

/// The route stays visible through setup, play and the result. Leaving the
/// page keeps the fight open, including a pending sync or an unsaved edit.
pub(super) fn path(
    run: &Run,
    reader: Option<&splat_party::party_sync::Reader>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let back = kit::Button::quiet("run-view-encounters", "View encounters")
        .density(Density::Scan)
        .hint("View encounters and keep this fight open")
        .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
            root.show_page(crate::Page::Encounters, cx);
        }));
    kit::button::inset_toolbar(back)
        .flex_none()
        .flex_wrap()
        .child(
            div()
                .id("run-encounter")
                .flex_1()
                .min_w_0()
                .child(kit::text::one_line(
                    Type::Small,
                    colors().muted,
                    run.name.clone(),
                ))
                .with_tooltip(run.name.clone()),
        )
        .children(
            reader
                .filter(|reader| reader.signed_in())
                .map(|reader| crate::gui::live_rolls::space(reader, cx)),
        )
        .child(super::save_status(run))
        .child(super::panel::fight_tabs(run, cx))
}

/// Setup and the live header open the same form, even when only its short label fits.
pub(super) fn add_to_fight(run: &Run, add_words: bool, cx: &mut Context<SplatRoot>) -> kit::Button {
    kit::Button::quiet(
        "run-add-to-fight",
        if add_words { "Add to fight" } else { "Add" },
    )
    .opens_form()
    .icon(icons::ADD)
    .name("Add to fight")
    .hint("Add an encounter group or a creature (Ctrl+G)")
    .density(Density::Read)
    .selected(run.page.panel() == Panel::Groups && !run.page.hide_panel())
    .on_click(on_run(cx, |run| run.show_arrivals()))
}

/// The header of the live view.
pub(super) fn live(
    run: &Run,
    reader: &splat_party::party_sync::Reader,
    width: gpui::Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> (gpui::Div, bool) {
    let c = colors();
    let nobody_present = run.state().nobody_present();
    let current = run
        .current()
        .and_then(|at| run.state().participants.get(at))
        .map(crate::encounter_run::Participant::shown_name);
    let scale = theme::RUN_REGULAR;
    let turn_size = px(scale.stat);
    let round = div()
        .flex_none()
        .ty(Type::Round)
        .text_size(turn_size)
        .line_height(turn_size * 1.25)
        .text_color(c.text)
        .child(format!("Round {}", run.state().round));
    let add_words = f32::from(width) >= crate::design::turn_heading::ADD_WORDS_FROM;
    let fitted = current
        .as_ref()
        .map(|name| fit_turn(run, name, width, scale, window));
    let letter = fitted.as_ref().is_none_or(|fitted| fitted.letter) && !run.page.lookup_open();
    let name = current.zip(fitted).map(|(name, fitted)| {
        let whole = format!("{name}\u{2019}s turn");
        let heading = div()
            .id("run-turn-name")
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .ty(Type::Title)
            .text_size(fitted.size)
            .text_color(c.text)
            .child(fitted.name.clone());
        // Tests read the words as drawn: `Turn heading: Guard 2 · Green`.
        kit::target(heading, format!("Turn heading: {}", fitted.name)).with_tooltip(whole)
    });
    let add = add_to_fight(run, add_words, cx);
    let add = if add_words { add.key("Ctrl+G") } else { add };
    let next = next_button(letter)
        .blocked(nobody_present.then_some(NOBODY_PRESENT))
        .on_click(
            cx.listener(|root: &mut SplatRoot, event: &gpui::ClickEvent, _, cx| {
                if let Some(run) = root.app.encounters.run_mut() {
                    if event.click_count() > 1 && run.page.started_by_click {
                        return;
                    }
                    run.page.started_by_click = false;
                    run.next_turn();
                    cx.notify();
                }
            }),
        );
    let first = kit::h_flex()
        .gap(GAP)
        .min_h(px((scale.hp * 1.6).max(36.0)))
        .child(name.map_or_else(
            || {
                div()
                    .flex_1()
                    .min_w_0()
                    .child(kit::body_text("Choose Mark present from a row menu."))
                    .into_any_element()
            },
            IntoElement::into_any_element,
        ))
        .child(round)
        .child(next);
    let sync = super::footer::sync_party(run, cx);
    let actions = kit::button::line(
        [
            super::footer::close_button(run, cx),
            super::footer::end_fight(cx),
            add,
        ]
        .into_iter()
        .chain(sync),
    );
    // Share one decision with the footer about where to show the sheet notice.
    let (notice, has_sheet) = notice_line(run, width, window, cx);
    let header = kit::v_flex()
        .flex_none()
        .child(path(run, Some(reader), cx))
        .child(first)
        .child(kit::gap(px(2.0)))
        .child(actions)
        .child(notice)
        .child(kit::gap(px(2.0)))
        .child(kit::rule());
    (header, has_sheet)
}

/// The notice line: on the left the most pressing notice, the turn's reminders and a sheet's
/// changes; on the right Undo.
fn notice_line(
    run: &Run,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> (gpui::Div, bool) {
    let c = colors();
    let strip = run.strip();
    let nobody_present = run.state().nobody_present();
    let reminders = run.turn_reminders();
    let reminder_width = |words: &str| reminder_button(words).width(window);
    let reserved = reminders.as_ref().map_or(px(0.), |(_, count, _)| {
        reminder_width(count) + theme::S + theme::XS * 2.
    });
    let alert = live_sync_alert(run, width, reserved, window);
    let measured = notice_width(run, alert.as_ref(), window);
    let mut left = kit::h_flex()
        .gap(theme::XS)
        .flex_1()
        .min_w_0()
        .overflow_hidden();
    // A sheet summary can take space from Undo, but must not hide the count
    // of turn reminders already visible beside a conflict.
    let sheet = sheet_in_header(run, width, measured, reserved, window);
    let has_sheet = sheet.is_some();
    let sheet_room = sheet
        .as_ref()
        .map_or(px(0.0), |form| sheet_width(window, form));
    let line = width - sheet_room;
    let (notice, state) = measured;
    // Only a state notice takes priority over the turn reminders.
    let next_width = notice;
    let notice = if state { notice } else { px(0.0) };
    // The line's `XS` gaps stand each side of the `S` spacer before the reminders.
    let available = line - notice - theme::L - theme::S - theme::XS * 2.0;
    let mut undo_room_now = undo_room(run, line, measured, window);
    if let Some((whole, count, _)) = &reminders {
        // Keep a due count even beside a conflict. Undo still has its
        // full action on hover, and a long sheet update can go below.
        for words in [whole, count] {
            let less = available - redo_width(window) - reminder_width(words);
            if less >= undo_width(window, "Undo", None) {
                undo_room_now = undo_room_now.min(less);
                break;
            }
        }
    }
    let room = available - undo_shown_width(run, undo_room_now, window, cx);
    let reminder = reminders.and_then(|(whole, count, full)| {
        [whole, count]
            .into_iter()
            .find(|words| reminder_width(words) <= room)
            .map(|words| (words, full))
    });
    if let Some(notice) = run.recording_notice.filter(|_| strip.conflict.is_none()) {
        left = left.child(
            div()
                .id("run-recording-silence")
                .flex_none()
                .whitespace_nowrap()
                .child(kit::status(&kit::Status::new(
                    icons::WARN,
                    "Recording silence",
                    c.result.warning,
                )))
                .with_tooltip(notice.to_owned()),
        );
        if alert.is_some() {
            left = left.child(kit::secondary_text("·"));
        }
    }
    if nobody_present && run.recording_notice.is_none() && strip.conflict.is_none() {
        left = left.child(
            div()
                .id("run-nobody-present")
                .min_w_0()
                .child(kit::status(&kit::Status::new(
                    icons::WARN,
                    "No participants are present",
                    c.result.warning,
                )))
                .with_tooltip(NOBODY_PRESENT.to_owned()),
        );
    } else if let Some(alert) = &alert {
        left = left.child(sync_status(alert, cx));
    }
    // A sheet's changes: a warning with `Log` and its close, on this line in the first of its
    // forms that fits; with no room, under the roster (`live::live_notice`).
    if let Some(form) = sheet {
        let detail = run.notice.clone().unwrap_or_else(|| form.clone());
        left = left
            .child(kit::gap(px(0.0)).w(theme::S))
            .child(sheet_notice(form, detail, cx));
    }
    let show_next = !state
        && reminder
            .as_ref()
            .is_none_or(|(words, _)| reminder_width(words) + theme::XS + next_width <= room);
    if let Some((words, full)) = reminder {
        left = left
            .child(kit::gap(px(0.0)).w(theme::S))
            .child(reminder_popup(
                "run-reminders",
                reminder_button(&words),
                full,
            ));
    }
    if show_next && let Some(next) = &strip.next {
        left = left.child(kit::text::one_line(
            Type::Small,
            c.turn.next,
            format!("Next: {next}"),
        ));
    }
    let row = kit::h_flex()
        .gap(theme::L)
        .h(Density::Read.control())
        .child(left)
        .child(undo(run, undo_room_now, window, cx));
    (row, has_sheet)
}

fn log_button() -> kit::Button {
    kit::Button::quiet("run-sheet-notice-log", "Log").density(Density::Read)
}

/// The sheet-change notice's width on the notice line: its mark and words, `Log`, its close
/// and their gaps.
fn sheet_width(window: &Window, form: &str) -> Pixels {
    measure::width(window, Type::Small, &format!("{} {form}", icons::WARN))
        + log_button().width(window)
        + Density::Read.control()
        + theme::L
        + theme::S
}

/// The form of a sheet's changes that the notice line has room for, beside its notice and
/// Undo's shortest form; none when it shows under
/// the roster, or when there is no such notice.
fn sheet_in_header(
    run: &Run,
    width: Pixels,
    measured: (Pixels, bool),
    reserved: Pixels,
    window: &Window,
) -> Option<String> {
    let summary = run
        .notice_summary
        .as_ref()
        .filter(|_| run.notice.is_some() && run.recording_notice.is_none())?;
    let undo = undo_room(run, px(0.0), measured, window);
    let label = run.undo_label();
    let shortest = run
        .undo_word_forms(&label)
        .into_iter()
        .next_back()
        .unwrap_or(label);
    let reserve = undo.max(undo_width(window, &shortest, None));
    let room = undo_room(run, width, measured, window) - reserve - reserved;
    crate::encounter_run::notice::header_sheet_forms(summary)
        .into_iter()
        .find(|form| sheet_width(window, form) <= room)
}

/// The room Undo has on the notice line: the line less its notice's
/// words and `L`. A state notice stays whole; only `Next: …` gives way, down to Undo's shortest
/// form with its target.
fn undo_room(run: &Run, width: Pixels, (notice, state): (Pixels, bool), window: &Window) -> Pixels {
    let room = width - notice - theme::L - redo_width(window);
    if state {
        return room;
    }
    if run.step_count() == 0 {
        return room.max(empty_undo_min_width(run, window));
    }
    // `Next: …` gives way to Undo's shortest form that still names its target.
    let label = run.undo_label();
    let shortest = run
        .undo_word_forms(&label)
        .into_iter()
        .rfind(|words| words.len() < label.len())
        .unwrap_or(label);
    room.max(undo_width(window, &shortest, None))
}

/// Width before the gap to Undo, and whether the notice must stay whole.
fn notice_width(run: &Run, alert: Option<&SyncAlert>, window: &Window) -> (Pixels, bool) {
    let strip = run.strip();
    let nobody_present = run.state().nobody_present();
    let small = |words: &str| measure::width(window, Type::Small, words);
    let recording = run.recording_notice.is_some() && strip.conflict.is_none();
    if let Some(alert) = alert {
        let mut width = small(&alert.words)
            + sync_extras(window, alert.icon, alert.review.is_some(), alert.connect);
        if recording {
            width += recording_width(window, true);
        }
        return (width, true);
    }
    if recording {
        return (recording_width(window, false), true);
    }
    let notice = if nobody_present {
        small("No participants are present") + theme::ICON_SLOT
    } else {
        strip
            .next
            .as_ref()
            .map_or(px(0.0), |next| small(&format!("Next: {next}")))
    };
    (notice + theme::S, nobody_present)
}

/// Keep the target of Undo. Drop the shortcut before shortening the label.
pub(super) fn undo_words(
    run: &Run,
    room: Pixels,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> (String, Option<&'static str>) {
    let label = run.undo_label();
    // The first effect form keeps four words and the entire target. Long
    // descriptions belong in the hover and accessible name even on a wide screen.
    let forms = run.undo_word_forms(&label);
    let first = forms
        .first()
        .filter(|words| words.contains('…') && label.starts_with("Undo: add effect "))
        .unwrap_or(&label);
    let key = undo_hint(run, window, cx);
    if undo_width(window, first, key) <= room {
        (first.clone(), key)
    } else if undo_width(window, first, None) <= room {
        (first.clone(), None)
    } else {
        (
            forms
                .into_iter()
                .find(|words| undo_width(window, words, None) <= room)
                .unwrap_or_else(|| "Undo".to_owned()),
            None,
        )
    }
}

/// The width Undo takes on the line in `room`: its button, or `Nothing to undo` beside it.
fn undo_shown_width(run: &Run, room: Pixels, window: &Window, cx: &Context<SplatRoot>) -> Pixels {
    let redo = redo_width(window);
    if run.step_count() == 0 {
        return empty_undo_width(run, window)
            + theme::S
            + measure::width(window, Type::Small, empty_undo_words(run, room, window))
            + redo;
    }
    let (words, key) = undo_words(run, room, window, cx);
    undo_width(window, &words, key) + redo
}

/// Keep Redo visible at the edge. A second click on Undo must never
/// land on Redo, even when the two steps have very different names.
pub(super) fn redo_width(window: &Window) -> Pixels {
    redo_button().width(window) + theme::S
}

fn redo_button() -> kit::Button {
    kit::Button::secondary("run-redo", "Redo")
        .icon(icons::REDO)
        .density(Density::Read)
}

/// Redo after Undo, while a step Undo took back can come back (`Run::redo_step`): `Redo`, its
/// whole label its name and hover. Its key is Ctrl+Shift+Z.
pub(super) fn redo(run: &Run, window: &Window, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    kit::h_flex()
        .flex_none()
        .justify_end()
        .w(redo_width(window) - theme::S)
        .child({
            let step = run.redo_label();
            let blocked = step.is_none().then_some("Undo a step to redo it.");
            let label = step.unwrap_or_else(|| "Redo".into());
            redo_button()
                .blocked(blocked)
                .name(label.clone())
                .hint(format!("{label} (Ctrl+Shift+Z)"))
                .on_click(on_run(cx, |run| {
                    run.redo();
                    if !run.ended() {
                        run.follow_with_keyboard();
                    }
                }))
        })
}

/// The shortest explanation beside a blocked Undo, including the gap and the button.
pub(super) fn empty_undo_min_width(run: &Run, window: &Window) -> Pixels {
    empty_undo_width(run, window)
        + theme::S
        + measure::width(window, Type::Small, "Nothing to undo")
}

fn empty_undo_words<'a>(run: &'a Run, room: Pixels, window: &Window) -> &'a str {
    let words = run.empty_undo_reason();
    if empty_undo_width(run, window) + theme::S + measure::width(window, Type::Small, words) <= room
    {
        words
    } else {
        "Nothing to undo"
    }
}

/// A blocked control has no key.
fn empty_undo_width(_run: &Run, window: &Window) -> Pixels {
    undo_width(window, "Undo", None)
}

/// Text fields own Ctrl+Z. Only Amount passes letters to the fight.
fn undo_hint(run: &Run, window: &Window, cx: &Context<SplatRoot>) -> Option<&'static str> {
    if run.state().phase != crate::encounter_run::Phase::Running {
        return Some(kit::undo_key::KEY);
    }
    // The first frame has no key dispatch tree yet.
    if run.page.lookup_open() || !window.focused(cx)?.is_rendered(window) {
        return None;
    }
    if window
        .context_stack()
        .iter()
        .any(|context| context.contains("RunAmount"))
    {
        Some("U")
    } else if kit::field::typing(window) {
        None
    } else {
        Some(kit::undo_key::KEY)
    }
}

/// The width of the header's Undo with these words (an icon, `Ctrl+Z` while the keys work).
fn undo_width(window: &Window, words: &str, key: Option<&'static str>) -> Pixels {
    let button = kit::undo_key::look(
        kit::Button::secondary("run-undo", words.to_owned()).density(Density::Read),
    );
    match key {
        Some(key) => button.key(key).width(window),
        None => button.width(window),
    }
}

/// The header's sheet notice: its words, then `Log` and its close `L` after them when they fit
/// on the words' line (`kit::Message`, `header_notice`).
fn sheet_notice(summary: String, detail: String, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    div().flex().min_w_0().child(
        kit::Message::new(kit::Tone::Warning, summary)
            .small()
            .whole("run-sheet-notice", detail)
            .action(log_button().on_click(on_run(cx, |run| {
                run.page.show(Panel::Log);
                run.page.request_close_lookup();
            })))
            .action(
                kit::IconButton::new("run-sheet-notice-dismiss", icons::CLOSE, "Dismiss").on_click(
                    on_run(cx, |run| {
                        run.notice = None;
                        run.notice_summary = None;
                    }),
                ),
            ),
    )
}

/// Undo with the newest step's words, or `Nothing to undo` beside the blocked Undo. Words too
/// long for `room` give up the key letter first, then shorten by the one rule (`undo_forms`),
/// then say `Undo` alone; the whole label stays its name and hover.
pub(super) fn undo(
    run: &Run,
    room: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let row = kit::h_flex().gap(theme::S).flex_none();
    if run.step_count() == 0 {
        let full = run.empty_undo_reason().to_owned();
        // Its words give way to the line's notice (Undo shortens first): cut to the room
        // beside the button, whole on hover.
        let words = empty_undo_words(run, room, window);
        let room = (room - empty_undo_width(run, window) - theme::S).max(px(0.0));
        return row
            .child(kit::target(
                div()
                    .id("run-nothing-to-undo")
                    .role(gpui::Role::Label)
                    .aria_label(full.clone())
                    .min_w_0()
                    .max_w(room)
                    .child(kit::text::one_line(Type::Small, c.muted, words.to_owned()))
                    .with_tooltip(full),
                format!("Nothing to undo: {words}"),
            ))
            .child(
                super::undo_button(
                    run,
                    &super::page_scope(),
                    ("run-undo", "Undo".into()),
                    Density::Read,
                    super::on_run_plain(cx, |_| {}),
                )
                .fixed_width(),
            )
            .child(redo(run, window, cx));
    }
    // Setup uses the kit's key routing. The running page owns Ctrl+Z itself.
    let (words, key) = undo_words(run, room, window, cx);
    let button = super::undo_button_keyed(
        run,
        &super::page_scope(),
        ("run-undo", words),
        (
            Density::Read,
            key.filter(|_| run.state().phase == crate::encounter_run::Phase::Running),
        ),
        super::on_run_plain(cx, |run| {
            run.undo();
            if run.state().phase == crate::encounter_run::Phase::Setup {
                run.page.return_to_side();
            } else {
                run.follow_with_keyboard();
            }
        }),
    );
    row.child(if key.is_some() {
        button
    } else {
        button.fixed_width()
    })
    .child(redo(run, window, cx))
}
