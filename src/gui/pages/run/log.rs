//! The fight's Log by round and turn. The newest turn is first, and its lines stand in the order
//! in which they happened, so the damage follows its attack.
use super::{CopyOf, named, panel};
use crate::design::memo::Revision;
use crate::encounter_run::{Panel, Run};
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, IntoElement, ListAlignment, ListState, ParentElement, SharedString,
    Styled, div, px,
};
use splat_combat::encounter_run::turn_in;
use std::rc::Rc;
use theme::{Type, colors};

#[derive(Clone, PartialEq)]
enum Row {
    /// `Round 2` or `Setup`, and whether it is the first row.
    Round(SharedString, bool),
    /// Whose turn it is.
    Turn(SharedString),
    Line(SharedString),
}

/// The rows of one Log at one revision of its run.
#[derive(Default)]
pub(super) struct Shown {
    of: Option<(uuid::Uuid, Revision, usize)>,
    rows: Rc<Vec<Row>>,
    list: Option<ListState>,
}

/// A turn in which nothing happened shows only while it is the newest one.
fn rows(log: &[String]) -> Vec<Row> {
    let mut turns: Vec<(Option<&str>, &str, Vec<&str>)> = vec![(None, "", Vec::new())];
    for line in log {
        let (before, turn) = match turn_in(line) {
            Some((before, round, who, after)) => (before, Some((round, who, after))),
            None => (line.as_str(), None),
        };
        let said = |words: &&str| !words.is_empty();
        if let Some((.., lines)) = turns.last_mut() {
            lines.extend(Some(before).filter(said));
        }
        if let Some((round, who, after)) = turn {
            turns.push((Some(round), who, Vec::from_iter(Some(after).filter(said))));
        }
    }
    let newest = turns.len() - 1;
    let shown = turns.into_iter().enumerate().rev();
    let shown = shown.filter(|(at, (.., lines))| *at == newest || !lines.is_empty());
    let mut rows = Vec::new();
    let mut last = None;
    for (_, (round, who, lines)) in shown {
        if last != Some(round) {
            let words = round.map_or_else(|| "Setup".into(), |round| format!("Round {round}"));
            rows.push(Row::Round(words.into(), last.is_none()));
            last = Some(round);
        }
        rows.extend(round.map(|_| Row::Turn(who.to_owned().into())));
        let lines = match round {
            None if newest > 0 => one_line_of_totals(lines),
            _ => Vec::from_iter(lines.into_iter().map(|line| line.to_owned().into())),
        };
        rows.extend(lines.into_iter().map(Row::Line));
    }
    rows
}

/// The roster shows each total, so after Setup one line says that they were set. The others stay.
fn one_line_of_totals(lines: Vec<&str>) -> Vec<SharedString> {
    let total = |line: &&str| line.starts_with("Initiative for ");
    let names = lines.iter().copied().filter(total);
    let names = names.map(|line| line.rsplit_once(": ").map_or(line, |(name, _)| name));
    let count = std::collections::BTreeSet::from_iter(names).len();
    let mut one = (count > 1).then(|| format!("Initiative set for {count} participants.").into());
    let folds = one.is_some();
    let shown = |line: &str| match folds && total(&line) {
        true => one.take(),
        false => Some(line.to_owned().into()),
    };
    lines.into_iter().filter_map(shown).collect()
}

impl Shown {
    /// The list has one row above those of the Log.
    fn follow(&mut self, run: &Run) -> (Rc<Vec<Row>>, ListState) {
        let log = &run.state().log;
        let of = (run.id(), run.revision().revision(), log.len());
        if self.of != Some(of) {
            if self.of.is_none_or(|(id, ..)| id != run.id()) {
                *self = Self::default();
            }
            let new = rows(log);
            let list = self.list();
            let older = self.rows.iter().rev().zip(new.iter().rev());
            let same = older.take_while(|(was, now)| was == now).count();
            list.splice(1..1 + self.rows.len() - same, new.len() - same);
            (self.of, self.rows) = (Some(of), Rc::new(new));
        }
        (self.rows.clone(), self.list())
    }

    fn list(&mut self) -> ListState {
        let new = || ListState::new(1, ListAlignment::Top, px(400.0));
        self.list.get_or_insert_with(new).clone()
    }
}

/// The newest rows, for the column beside the card.
pub(super) fn recent(page: &super::State, run: &Run, count: usize, ty: Type) -> gpui::Div {
    let (rows, _) = page.log.borrow_mut().follow(run);
    kit::v_flex().children(rows.iter().take(count).map(|row| draw(row, ty)))
}

/// The whole Log, with only its rows in view built.
pub(super) fn render(
    page: &super::State,
    run: &Run,
    ty: Type,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if run.state().log.is_empty() {
        return kit::empty_state(
            icons::SESSIONS,
            "No log entries yet",
            "Start round 1 or open Edit to add a note.",
            None::<AnyElement>,
        )
        .into_any_element();
    }
    let top = kit::virtual_list::visible_rows(cx, move |root: &mut SplatRoot, _, _, cx| {
        let run = root.app.encounters.run()?;
        let copy = root.pages.run.copy_button(run, CopyOf::Log, cx);
        let copy = copy.hint("Copy the whole Log as text, oldest first.");
        let sync = (!super::is_running(run)).then(|| panel::sync_block(run, cx));
        let top = kit::v_flex().children(sync.flatten());
        Some(
            top.child(kit::button::flush_toolbar(copy))
                .into_any_element(),
        )
    });
    let id = named(panel::body_id(run, Panel::Log, 0));
    let (rows, list) = page.log.borrow_mut().follow(run);
    kit::measured_column(id, &list, move |at, window, cx| {
        let row = match at.checked_sub(1) {
            Some(at) => rows.get(at).map(|row| draw(row, ty).into_any_element()),
            None => top(0..1, window, cx).pop(),
        };
        row.unwrap_or_else(|| div().into_any_element())
    })
    .into_any_element()
}

/// The dice of a damage roll are quiet: the line of the damage follows them.
fn draw(row: &Row, ty: Type) -> gpui::Div {
    let c = colors();
    match row {
        Row::Round(words, first) => kit::group_heading(words, 0, *first),
        Row::Turn(who) => kit::text(ty, c.muted, who.clone()).pt(theme::XS),
        Row::Line(words) => {
            let dice = words.contains(": damage ") && words.contains("] = ");
            let ink = if dice { c.muted } else { c.text };
            let line = kit::text(ty, ink, words.clone());
            div().pl(theme::M).pt(px(2.0)).child(line)
        }
    }
}

#[cfg(test)]
#[test]
fn the_log_goes_by_round_and_turn_with_the_newest_turn_first() {
    let log = [
        "Bridge Ambush opened.",
        "Initiative for Mara: 12.",
        "Initiative for Wolf: 9.",
        "Initiative for Mara: 14.",
        "NPC initiative: Wolf 9.",
        "Round 1: Mara’s turn. Lair action at 20.",
        "Mara, Bow → Wolf: 17 vs AC 13 (1d20 + 5: [12]).",
        "6 damage to Wolf (Mara, Bow); 5 HP left.",
        "Round 1: Wolf’s turn.",
        "Round 2: Mara’s turn.",
        "Remove Mara from the fight. Round 2: Wolf’s turn.",
    ];
    let shown = rows(&log.map(str::to_owned));
    let shown: Vec<_> = shown
        .iter()
        .map(|row| match row {
            Row::Round(words, _) => format!("# {words}"),
            Row::Turn(who) => format!("## {who}"),
            Row::Line(words) => words.to_string(),
        })
        .collect();
    let wanted = [
        "# Round 2",
        "## Wolf",
        "## Mara",
        "Remove Mara from the fight.",
        "# Round 1",
        "## Mara",
        "Lair action at 20.",
        log[6],
        log[7],
        "# Setup",
        log[0],
        "Initiative set for 2 participants.",
        log[4],
    ];
    assert_eq!(shown, wanted);
    // Before round 1 each total has its line.
    let setup = rows(
        &log[..5]
            .iter()
            .map(|line| line.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(setup.len(), 6);
}
