//! The live run's header: the round and whose
//! turn it is, `Add to fight` and `Next turn`; under them the notice line (what sync needs, the
//! next turn, the turn's reminders, a sheet's changes) and Undo.
use super::measure;
use super::{on_command, on_run};
use crate::encounter_run::{Command, NOBODY_PRESENT, Panel, Run};
use crate::gui::kit::WithTooltip;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::prelude::*;
use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, Pixels, StatefulInteractiveElement,
    Styled, Window, div, px,
};
use theme::{Density, Type, TypeExt, colors};

/// What sync needs from the DM, on the notice line: the icon, the words and their colour.
struct SyncAlert {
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

/// The sync alert the notice line shows, if any, by its order of importance.
fn sync_alert(run: &Run, width: Pixels, window: &Window) -> Option<SyncAlert> {
    let c = colors();
    let strip = run.strip();
    let party_sync_off = run.party_sync_off();
    let offline = run
        .account_status
        .map_or(c.connection.offline, |status| theme::color(status.color));
    // A name wider than the line beside the bare Undo shortens, as the dock's name does; its words
    // before it stay, and the whole words are its hover and name.
    let needs_connection =
        strip.sync_stopped || (run.sync_needs_sign_in() && !run.party_sync_off());
    let small = |words: &str| measure::width(window, Type::Small, words);
    // The Undo the line really draws at its shortest (with `Nothing to undo` beside it while
    // the history is empty), and a recording notice before the alert.
    let undo = if run.step_count() == 0 {
        empty_undo_min_width(run, window)
    } else {
        undo_width(window, "Undo", false)
    };
    let recording = if run.recording_notice.is_some() && strip.conflict.is_none() {
        small("Recording silence") + theme::ICON_SLOT + theme::L
    } else {
        px(0.0)
    };
    let room = width
        - undo
        - redo_width(window)
        - recording
        - theme::L
        - theme::S
        - theme::ICON_SLOT
        - if needs_connection {
            small("Connect to sync") + theme::XS + theme::S * 2.0
        } else {
            px(0.0)
        };
    let named = |icon, prefix: &str, name: &str, color| {
        let full = format!("{prefix}{name}");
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
            icon,
            words,
            full,
            color,
        })
    };
    let alert = |icon, words: String, color| {
        Some(SyncAlert {
            icon,
            full: words.clone(),
            words,
            color,
        })
    };
    if let Some(name) = &strip.conflict {
        named(icons::WARN, "Sync conflict: ", name, c.sync.conflict)
    } else if strip.sync_stopped {
        alert(icons::OFFLINE, "Signed out of D&D Beyond".into(), offline)
    } else if run.sync_needs_sign_in() && !party_sync_off {
        alert(icons::SYNC_OFF, "Not connected".into(), offline)
    } else if !strip.unsent.is_empty() {
        alert(
            icons::WARN,
            "Changes kept in Splat, not sent".into(),
            c.result.warning,
        )
    } else if let Some(name) = &strip.sync_error {
        named(icons::ERROR, "Sync error: ", name, c.result.error)
    } else {
        None
    }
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
    let keys_work = !run.lookup_open;
    let next_width = |letter: bool| {
        measure::width(window, Type::Heading, "Next turn")
            + theme::M * 2.0
            + theme::ICON_SLOT
            + if letter {
                theme::S + measure::width(window, Type::Small, "N")
            } else {
                px(0.0)
            }
    };
    let round_width = measure::width_at(
        window,
        Type::Round,
        Some(turn),
        &format!("Round {}", run.state.round.max(1)),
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
        run.state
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
            Words::Letters => letters(name, |cut| at(least, cut) <= room).map(|cut| (cut, least)),
        };
        if let Some((name, size)) = chosen {
            return Fitted { name, size, letter };
        }
    }
    // No candidate fits: one letter and the copy mark, clipped to its room.
    Fitted {
        name: letters(name, |cut| {
            cut.chars().take_while(|c| *c != '…').count() <= 1
        })
        .unwrap_or_default(),
        size: least,
        letter: false,
    }
}

/// The most letters of the name's first word that `fit` allows, then `…`, then the copy mark of
/// a numbered name (`Seraph… 12`). At least one letter.
fn letters(name: &str, fit: impl Fn(&str) -> bool) -> Option<String> {
    let words: Vec<&str> = name.split_whitespace().collect();
    let first: Vec<char> = words.first().copied().unwrap_or(name).chars().collect();
    let mark = words
        .last()
        .filter(|last| {
            words.len() > 1
                && (last.chars().all(|c| c.is_ascii_digit()) || last.chars().count() == 1)
        })
        .map_or_else(String::new, |last| format!(" {last}"));
    (1..=first.len())
        .rev()
        .map(|count| format!("{}…{mark}", first[..count].iter().collect::<String>()))
        .find(|cut| fit(cut))
}

/// The route stays visible through setup, play and the result. Leaving the
/// page keeps the fight open, including a pending sync or an unsaved edit.
pub(super) fn path(run: &Run, cx: &mut Context<SplatRoot>) -> gpui::Div {
    kit::h_flex()
        .flex_none()
        .gap(theme::S)
        .pl(theme::ICON_SLOT + theme::S)
        .child(
            kit::Button::quiet("run-back-encounters", "Encounters")
                .line_start()
                .icon(icons::HISTORY_BACK)
                .density(Density::Scan)
                .name("Back to Encounters")
                .hint("Return to Encounters and keep this fight open")
                .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
                    root.show_page(crate::Page::Encounters, cx);
                })),
        )
        .child(
            div()
                .id("run-encounter")
                .min_w_0()
                .child(kit::text::one_line(
                    Type::Small,
                    colors().muted,
                    run.name.clone(),
                ))
                .with_tooltip(run.name.clone()),
        )
        .children(run.copy_label.clone().map(kit::secondary_text))
}

/// The header of the live view.
pub(super) fn live(
    run: &Run,
    reader: &splat_party::party_sync::Reader,
    width: gpui::Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let nobody_present = !run.state.participants.iter().any(|p| p.present);
    let current = run
        .current()
        .and_then(|at| run.state.participants.get(at))
        .map(crate::encounter_run::Participant::shown_name);
    let scale = theme::RUN_REGULAR;
    let turn_size = px(scale.stat);
    let round = div()
        .flex_none()
        .ty(Type::Round)
        .text_size(turn_size)
        .line_height(turn_size * 1.25)
        .text_color(c.text)
        .child(format!("Round {}", run.state.round));
    let add_words = f32::from(width) >= crate::design::turn_heading::ADD_WORDS_FROM;
    let fitted = current
        .as_ref()
        .map(|name| fit_turn(run, name, width, scale, window));
    let letter = fitted.as_ref().is_none_or(|fitted| fitted.letter) && !run.lookup_open;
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
    let add = kit::Button::quiet(
        "run-add-to-fight",
        if add_words { "Add to fight" } else { "Add" },
    )
    .icon(icons::ADD)
    .name("Add to fight")
    .hint("Add an encounter group or a creature (Ctrl+G)")
    .density(Density::Read)
    .selected(run.panel == Panel::Groups && !run.hide_panel)
    .on_click(on_run(cx, |run| run.show_arrivals()));
    let next = kit::Button::primary("run-next-turn", "Next turn")
        .icon(icons::NEXT)
        .density(Density::Glance)
        .blocked(nobody_present.then_some(NOBODY_PRESENT))
        .on_click(on_command(cx, Command::Next));
    let next = if letter { next.key("N") } else { next };
    let first = kit::h_flex()
        .gap(GAP)
        .min_h(px((scale.hp * 1.6).max(36.0)))
        .child(name.map_or_else(
            || div().flex_1().into_any_element(),
            IntoElement::into_any_element,
        ))
        .child(round)
        .child(next);
    let reference = |id, label, panel, cx: &mut Context<SplatRoot>| {
        kit::Button::quiet(id, label)
            .density(Density::Read)
            .selected(run.panel == panel)
            .on_click(on_run(cx, move |run| {
                run.panel = if run.panel == panel {
                    Panel::Reference
                } else {
                    panel
                };
            }))
    };
    let sync = super::footer::sync_party(run, cx).map(|button| {
        if run.party_sync_off() {
            button.name("Sync off for the party")
        } else {
            button
        }
    });
    let options = kit::Button::quiet("run-options", "Run options")
        .line_start()
        .icon_after(icons::DOWN)
        .density(Density::Read);
    let log = reference("run-log", "Log", Panel::Log, cx);
    let prep = reference("run-prep-open", "Prep", Panel::Encounter, cx);
    // Count both gaps around the spacer and the menu's trailing chevron.
    let actions_width = options.width(window) - options.hang()
        + theme::XS
        + measure::icon_width(window, Type::Body, icons::DOWN)
        + add.width(window)
        + log.width(window)
        + prep.width(window)
        + sync
            .as_ref()
            .map_or(px(0.), |button| button.width(window) + theme::XS)
        + theme::XS * 5.;
    let actions = kit::h_flex()
        .gap(theme::XS)
        .flex_wrap()
        .child(super::footer::options(run, options, cx))
        .child(add)
        .child(log)
        .child(prep)
        .children(sync)
        .when(run.strip().not_saved, |bar| {
            bar.child(super::save_status(run))
        });
    let notice = nobody_present
        || run.recording_notice.is_some()
        || sync_alert(run, width, window).is_some()
        || run.turn_reminders().is_some()
        || sheet_in_header(run, width, window).is_some();
    let room = width - actions_width - redo_width(window);
    let separate = notice || run.strip().not_saved || room < empty_undo_min_width(run, window);

    kit::v_flex()
        .flex_none()
        .child(path(run, cx).child(crate::gui::live_rolls::space(reader, cx)))
        .child(first)
        .child(kit::gap(px(2.0)))
        .child(actions.when(!separate, |bar| {
            bar.child(div().flex_1()).child(undo(run, room, window, cx))
        }))
        .when(separate, |bar| {
            bar.child(notice_line(run, width, window, cx))
        })
        .child(kit::gap(px(2.0)))
        .child(kit::rule())
}

/// The notice line: on the left the most pressing notice, the turn's reminders and a sheet's
/// changes; on the right Undo.
fn notice_line(
    run: &Run,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let strip = run.strip();
    let nobody_present = !run.state.participants.iter().any(|p| p.present);
    let alert = sync_alert(run, width, window);
    let needs_connection =
        strip.sync_stopped || (run.sync_needs_sign_in() && !run.party_sync_off());
    let mut left = kit::h_flex()
        .gap(theme::XS)
        .flex_1()
        .min_w_0()
        .overflow_hidden();
    // A sheet summary can take space from Undo, but must not hide the count
    // of turn reminders already visible beside a conflict.
    let sheet = sheet_in_header(run, width, window);
    let sheet_room = sheet
        .as_ref()
        .map_or(px(0.0), |form| sheet_width(window, form));
    let line = width - sheet_room;
    let reminders = run.turn_reminders();
    let reminder_width = |words: &str| {
        measure::icon_width(window, Type::Small, icons::PIN)
            + theme::XS
            + measure::width(window, Type::Small, words)
    };
    let (notice, state) = notice_width(run, line, window);
    // `Next: …` gives way to the reminders (the roster marks NEXT on its row).
    let notice = if state { notice } else { px(0.0) };
    // The line's `XS` gaps stand each side of the `S` spacer before the reminders.
    let available = line - notice - theme::L - theme::S - theme::XS * 2.0;
    let mut undo_room_now = undo_room(run, line, window);
    if let Some((whole, count, _)) = &reminders {
        // Shorten the previous step before a reminder for this turn. A state notice
        // keeps priority. Beside a sheet change and conflict, reserve at least the count.
        let reserve = if !state {
            Some(whole)
        } else if sheet.is_some() && strip.conflict.is_some() {
            Some(count)
        } else {
            None
        };
        if let Some(words) = reserve {
            let less = available - redo_width(window) - reminder_width(words);
            if less >= undo_width(window, "Undo", false) {
                undo_room_now = undo_room_now.min(less);
            }
        }
    }
    let room = available - undo_shown_width(run, undo_room_now, window);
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
    let mut next_shown = false;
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
        if strip.conflict.is_some() {
            // Whole on its line, as the sync alert: its words are already fitted to the room.
            left = left.child(
                div().flex_none().whitespace_nowrap().child(
                    kit::status_link(
                        "run-review-conflict",
                        kit::Status::new(alert.icon, alert.words.clone(), alert.color),
                    )
                    .hint(alert.full.clone())
                    .on_click(kit::clicked(cx, |root| super::review_conflict(root, None))),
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
        if needs_connection {
            left = left.child(kit::gap(px(0.0)).w(theme::XS)).child(
                kit::Button::quiet("run-connect-to-sync", "Connect to sync")
                    .plain()
                    .density(Density::Read)
                    .on_click(on_run(cx, |run| run.wants_sign_in = true)),
            );
        }
    } else if run.recording_notice.is_none()
        && reminder.is_none()
        && let Some(next) = &strip.next
    {
        next_shown = true;
        left = left.child(kit::text::one_line(
            Type::Small,
            c.turn.next,
            format!("Next: {next}"),
        ));
    }
    let _ = next_shown;
    // A sheet's changes: a warning with `Log` and its close, on this line in the first of its
    // forms that fits; with no room, under the roster (`live::live_notice`).
    if let Some(form) = sheet {
        let detail = run.notice.clone().unwrap_or_else(|| form.clone());
        left = left
            .child(kit::gap(px(0.0)).w(theme::S))
            .child(sheet_notice(form, detail, cx));
    }
    if let Some((words, full)) = reminder {
        left = left
            .child(kit::gap(px(0.0)).w(theme::S))
            .child(super::turn_reminder("run-turn-reminders", words, full));
    }
    kit::h_flex()
        .gap(theme::L)
        .h(Density::Read.control())
        .child(left)
        .child(undo(run, undo_room_now, window, cx))
}

/// The sheet-change notice's width on the notice line: its mark and words, `Log`, its close
/// and their gaps.
fn sheet_width(window: &Window, form: &str) -> Pixels {
    measure::width(window, Type::Small, &format!("{} {form}", icons::WARN))
        + measure::width(window, Type::Body, "Log")
        + Density::Read.control()
        + theme::L
        + theme::S * 3.0
}

/// The form of a sheet's changes that the notice line has room for, beside its notice and
/// Undo's shortest form; none when it shows under
/// the roster, or when there is no such notice.
pub(super) fn sheet_in_header(run: &Run, width: Pixels, window: &Window) -> Option<String> {
    let summary = run
        .notice_summary
        .as_ref()
        .filter(|_| run.notice.is_some() && run.recording_notice.is_none())?;
    let undo = undo_room(run, px(0.0), window).max(px(0.0));
    let label = run.undo_label();
    let shortest = run
        .undo_word_forms(&label)
        .into_iter()
        .next_back()
        .unwrap_or(label);
    let reserve = undo.max(undo_width(window, &shortest, false));
    let notice = width - undo_room(run, width, window) - theme::L;
    let room = width - notice - reserve - theme::L;
    crate::encounter_run::notice::header_sheet_forms(summary)
        .into_iter()
        .find(|form| sheet_width(window, form) <= room)
}

/// The room Undo has on the notice line: the line less its notice's
/// words and `L`. A state notice stays whole; only `Next: …` gives way, down to Undo's shortest
/// form with its target.
fn undo_room(run: &Run, width: Pixels, window: &Window) -> Pixels {
    let (notice, state) = notice_width(run, width, window);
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
    room.max(undo_width(window, &shortest, false))
}

/// The notice's width on the line with its gap (`S`), and whether it is a state notice, which
/// stays whole.
fn notice_width(run: &Run, width: Pixels, window: &Window) -> (Pixels, bool) {
    let strip = run.strip();
    let nobody_present = !run.state.participants.iter().any(|p| p.present);
    let alert = sync_alert(run, width, window);
    let needs_connection =
        strip.sync_stopped || (run.sync_needs_sign_in() && !run.party_sync_off());
    let small = |words: &str| measure::width(window, Type::Small, words);
    let state = alert.is_some() || run.recording_notice.is_some() || nobody_present;
    let notice = if run.recording_notice.is_some() && strip.conflict.is_none() {
        small("Recording silence")
            + theme::ICON_SLOT
            + alert
                .as_ref()
                .map_or(px(0.0), |alert| small(&alert.words) + theme::L)
    } else if let Some(alert) = &alert {
        small(&alert.words)
            + theme::ICON_SLOT
            + if needs_connection {
                small("Connect to sync") + theme::XS + theme::S * 2.0
            } else {
                px(0.0)
            }
    } else if nobody_present {
        small("No participants are present") + theme::ICON_SLOT
    } else {
        strip
            .next
            .as_ref()
            .map_or(px(0.0), |next| small(&format!("Next: {next}")))
    };
    (notice + theme::S, state)
}

/// Keep the target of Undo. Drop the shortcut before shortening the label.
pub(super) fn undo_words(run: &Run, room: Pixels, window: &Window) -> (String, bool) {
    let label = run.undo_label();
    let shortcut = if run.ended() {
        Some(kit::undo_key::KEY)
    } else {
        (!run.lookup_open).then_some("U")
    };
    if measure::button_width(window, &label, true, shortcut) <= room {
        (label, shortcut.is_some())
    } else if undo_width(window, &label, false) <= room {
        (label, false)
    } else {
        (
            run.undo_word_forms(&label)
                .into_iter()
                .find(|words| undo_width(window, words, false) <= room)
                .unwrap_or_else(|| "Undo".to_owned()),
            false,
        )
    }
}

/// The width Undo takes on the line in `room`: its button, or `Nothing to undo` beside it.
fn undo_shown_width(run: &Run, room: Pixels, window: &Window) -> Pixels {
    let redo = redo_width(window);
    if run.step_count() == 0 {
        return empty_undo_width(run, window)
            + theme::S
            + measure::width(window, Type::Small, empty_undo_words(run, room, window))
            + redo;
    }
    let (words, key) = undo_words(run, room, window);
    undo_width(window, &words, key) + redo
}

/// Keep Redo's place empty until a step is available. A second click on Undo must
/// never land on Redo, even when the two steps have very different names.
fn redo_width(window: &Window) -> Pixels {
    measure::button_width(window, "Redo", true, None).ceil() + theme::S
}

/// Redo after Undo, while a step Undo took back can come back (`Run::redo_step`): `Redo`, its
/// whole label its name and hover. Its key is Ctrl+Shift+Z.
pub(super) fn redo(run: &Run, window: &Window, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    kit::h_flex()
        .flex_none()
        .justify_end()
        .w(redo_width(window) - theme::S)
        .children(run.redo_label().map(|label| {
            kit::Button::secondary("run-redo", "Redo")
                .icon(icons::REDO)
                .density(Density::Read)
                .name(label.clone())
                .hint(format!("{label} (Ctrl+Shift+Z)"))
                .on_click(on_run(cx, |run| {
                    run.redo();
                    run.follow_with_keyboard();
                }))
        }))
}

/// The shortest explanation beside a blocked Undo, including the gap and the button.
fn empty_undo_min_width(run: &Run, window: &Window) -> Pixels {
    empty_undo_width(run, window)
        + theme::S
        + measure::width(window, Type::Small, "Nothing to undo")
}

fn empty_undo_words<'a>(run: &'a Run, room: Pixels, window: &Window) -> &'a str {
    let words = run.empty_undo_words();
    if empty_undo_width(run, window) + theme::S + measure::width(window, Type::Small, words) <= room
    {
        words
    } else {
        "Nothing to undo"
    }
}

/// The blocked Undo as `undo_button` draws it while there is nothing to undo: `Undo`, and its
/// key letter while the keys work (Running, Lookup closed).
fn empty_undo_width(run: &Run, window: &Window) -> Pixels {
    let key = matches!(run.state.phase, crate::encounter_run::Phase::Running) && !run.lookup_open;
    undo_width(window, "Undo", key)
}

/// The width of the header's Undo with these words (an icon, `U` while the keys work).
fn undo_width(window: &Window, words: &str, key: bool) -> Pixels {
    measure::button_width(window, words, true, key.then_some("U"))
}

/// The header's sheet notice: its words, then `Log` and its close `L` after them when they fit
/// on the words' line (`kit::Message`, `header_notice`).
fn sheet_notice(summary: String, detail: String, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    div().flex().min_w_0().child(
        kit::Message::new(kit::Tone::Warning, summary)
            .small()
            .whole("run-sheet-notice", detail)
            .action(
                kit::Button::quiet("run-sheet-notice-log", "Log")
                    .plain()
                    .density(Density::Read)
                    .on_click(on_run(cx, |run| {
                        run.panel = Panel::Log;
                        run.close_lookup = true;
                    })),
            )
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
fn undo(run: &Run, room: Pixels, window: &Window, cx: &mut Context<SplatRoot>) -> impl IntoElement {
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
    // Measured (`undo_words`): it never shows `Ctrl+Z`; its key is `U`, and Ctrl+Z.
    let (words, key) = undo_words(run, room, window);
    row.child(
        super::undo_button_keyed(
            run,
            &super::page_scope(),
            ("run-undo", words),
            (Density::Read, key),
            super::on_run_plain(cx, |run| {
                run.undo();
                run.follow_with_keyboard();
            }),
        )
        .fixed_width(),
    )
    .child(redo(run, window, cx))
}
