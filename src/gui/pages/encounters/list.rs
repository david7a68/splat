//! The list of fights in progress, encounters, groups and played fights, beside the details of
//! the chosen one.

use super::*;
use crate::EncounterSection as Section;
use crate::encounter_run::{RunTarget, WordsClock};
use crate::encounters::RESUME_FIGHT;
use crate::gui::kit::WithTooltip as _;
use crate::gui::pages::screen::placement;
use crate::gui::pages::sessions::with_plan;
use crate::gui::theme::{Density, L, LINE_GAP, LIST_MEASURE, M, MIN_TARGET, PANEL_MIN_WIDTH};
use crate::sessions::page::AddFile;
use gpui::px;
use splat_content_ui::content_actions::content_issue_count;
use splat_encounters_ui::encounters::{
    Body, FoundBy, ItemKey, Ledger, ListAction, ListRow, RowItem, RowKind, Shown, Story,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

pub(super) const LEDGER_COLUMNS: Pixels =
    px(crate::design::PANEL_MIN_WIDTH * 2.0 + crate::design::L);
const SECTIONS: [Section; 3] = [Section::Ready, Section::Groups, Section::History];
const TABS: &str = "encounters-sections";
const XP: Pixels = px(64.0);
const RATING: Pixels = px(88.0);

/// The heading and its rows use the same space. A narrow Ready row puts XP under the rating.
#[derive(Clone, Copy, PartialEq)]
enum Figures {
    Separate,
    Stacked,
    XpOnly,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) search: String,
    pub(crate) keys: kit::KeyList,
    pub(crate) column: Option<Column>,
    /// The row that each section returns to.
    chosen: [Option<String>; 3],
    /// A delete took the last row of its section, or the fight on screen ended and closed.
    /// No row is chosen until the DM moves.
    emptied: bool,
    /// The question that a row asked.
    asked: Option<Asked>,
    /// The question closed: the keyboard goes back to the list.
    refocus: bool,
    pub(super) details: details::State,
}

/// The question over the list.
enum Asked {
    Rename {
        note: Shown,
        words: String,
        error: Option<String>,
        /// The field takes the keyboard on its first frame.
        focus: bool,
    },
    DeleteFight {
        name: String,
        detail: String,
        action: ListAction,
    },
}

/// The rows on screen, for one ledger, one search and one section.
pub(crate) struct Column {
    pub(crate) ledger: Arc<Ledger>,
    words: String,
    section: Section,
    counts: [usize; 3],
    /// The number of hidden fights in progress, and the first of them.
    paused: Option<(usize, String)>,
    pub(crate) lines: Rc<[Line]>,
    index: Rc<kit::RowIndex>,
    /// What the search found in each row.
    found: BTreeMap<usize, FoundBy>,
    /// The words of a row that the search found and the row does not show else.
    excerpts: RefCell<HashMap<usize, (WordsClock, Option<SharedString>)>>,
    /// The best match, the first row of the section, else the first fight in progress.
    first: Option<usize>,
    pub(crate) list: gpui::ListState,
}

#[derive(Clone, Hash)]
pub(crate) enum Line {
    Issues,
    Heading {
        title: String,
        count: usize,
    },
    Words(String),
    /// The words of the search that found nothing here.
    NoMatches(String),
    /// The names of the number columns.
    Columns,
    Divider,
    NewGroup,
    Row(usize),
}

impl Column {
    fn new(
        ledger: Arc<Ledger>,
        words: String,
        found: BTreeMap<usize, FoundBy>,
        mut section: Section,
        jump: bool,
    ) -> Self {
        let mut runs = Vec::new();
        let mut drafts = Vec::new();
        let mut unread = Vec::new();
        let mut sections = [Vec::new(), Vec::new(), Vec::new()];
        for &at in found.keys() {
            let row = &ledger.rows[at];
            let tab = row.section() as usize;
            match row.kind {
                RowKind::Draft { .. } => drafts.push((at, tab)),
                RowKind::Run { .. } => runs.push(at),
                RowKind::Unread(_) => unread.push(at),
                RowKind::Ready { .. } | RowKind::Group { .. } | RowKind::Past { .. } => {
                    sections[tab].push(at);
                }
            }
        }
        // A stable sort: equal matches keep the order of the list.
        sections[0].sort_by_key(|at| found[at]);
        let counts = [0, 1, 2]
            .map(|at| sections[at].len() + drafts.iter().filter(|(_, tab)| *tab == at).count());
        if jump && counts[section as usize] == 0 {
            let found = SECTIONS.into_iter().find(|tab| counts[*tab as usize] > 0);
            section = found.unwrap_or(section);
        }
        let mut paused = None;
        if section != Section::Ready && !runs.is_empty() {
            paused = Some((runs.len(), ledger.rows[runs[0]].id.clone()));
            runs.clear();
        }
        let heading = |title: String, count| Line::Heading { title, count };
        let mut lines = Vec::new();
        if !ledger.issues.is_empty() {
            lines.push(Line::Issues);
        }
        lines.extend(
            drafts
                .into_iter()
                .filter(|(_, tab)| *tab == section as usize)
                .map(|(at, _)| Line::Row(at)),
        );
        if !runs.is_empty() || !unread.is_empty() || ledger.runs_unread.is_some() {
            let order = ledger.runs_order.map(|order| format!(" · {order}"));
            let title = format!("In progress{}", order.unwrap_or_default());
            lines.push(heading(title, runs.len()));
            lines.extend(ledger.runs_unread.clone().map(Line::Words));
            lines.extend(runs.iter().chain(&unread).map(|at| Line::Row(*at)));
            lines.push(Line::Divider);
        }
        let rows = &sections[section as usize];
        let searched = !words.trim().is_empty();
        if counts[section as usize] == 0 && searched {
            lines.push(Line::NoMatches(words.clone()));
        } else if counts[section as usize] == 0 {
            lines.extend(nothing(&ledger, section).into_iter().map(Line::Words));
            lines.extend((section == Section::Groups).then_some(Line::NewGroup));
        } else if !rows.is_empty() && section != Section::History {
            lines.push(Line::Columns);
        }
        for set in rows.chunk_by(|a, b| ledger.rows[*a].under == ledger.rows[*b].under) {
            let under = &ledger.rows[set[0]].under;
            // The best match comes first in a search, wherever it is planned.
            if !under.is_empty() && !(searched && section == Section::Ready) {
                lines.push(heading(under.clone(), set.len()));
            }
            lines.extend(set.iter().map(|at| Line::Row(*at)));
        }
        if section == Section::History && !unread.is_empty() {
            lines.push(heading("Unreadable".into(), unread.len()));
            let names = unread.iter().map(|at| &ledger.rows[*at].name);
            lines.extend(names.map(|name| Line::Words(format!("{name} · See In progress"))));
        }
        let id = |line: &Line| match line {
            Line::Row(at) if !matches!(ledger.rows[*at].kind, RowKind::Unread(_)) => {
                Some(ledger.rows[*at].id.clone().into())
            }
            _ => None,
        };
        let mut shown = (0..lines.len()).filter(|at| id(&lines[*at]).is_some());
        let kind = |at: usize| match lines[at] {
            Line::Row(row) => Some(&ledger.rows[row].kind),
            _ => None,
        };
        let run = |at: &usize| matches!(kind(*at), Some(RowKind::Run { .. }));
        let open = |at: &usize| searched || !run(at);
        let best = |at: &usize| match lines[*at] {
            Line::Row(row) => found.get(&row).copied(),
            _ => None,
        };
        let first = shown.clone().filter(open).min_by_key(best).or(shown.next());
        let index = Rc::new(kit::RowIndex::new(lines.iter().map(id)));
        let list = gpui::ListState::new(lines.len(), gpui::ListAlignment::Top, px(400.0));
        Self {
            words,
            section,
            counts,
            paused,
            index,
            found,
            excerpts: RefCell::default(),
            first,
            list,
            lines: lines.into(),
            ledger,
        }
    }

    pub(crate) fn row(&self, line: usize) -> Option<&ListRow> {
        match self.lines.get(line)? {
            Line::Row(at) => self.ledger.rows.get(*at),
            _ => None,
        }
    }

    /// The row that takes the place of `gone`: the next one of its group, else the one before it.
    /// Then the same in its section. `None`: the section is empty.
    fn after(&self, gone: &str, rows: &kit::RowIndex) -> Option<String> {
        let at = self.index.row_of(gone)?;
        let own = self.row(at)?;
        let kind = std::mem::discriminant(&own.kind);
        let near = || (at + 1..self.lines.len()).chain((0..at).rev());
        let near = || near().filter_map(|at| self.row(at));
        let near = || near().filter(|row| rows.row_of(&row.id).is_some());
        let mut same = near().filter(|row| std::mem::discriminant(&row.kind) == kind);
        let mut group = near()
            .filter(|row| std::mem::discriminant(&row.kind) == kind && row.under == own.under);
        Some(group.next().or_else(|| same.next())?.id.clone())
    }

    /// The line that shows why the search found row `at`, when `shown` does not say it.
    fn excerpt(
        &self,
        at: usize,
        shown: &[&str],
        clock: WordsClock,
        terms: &[String],
        notes: Option<&str>,
    ) -> Option<SharedString> {
        let by = *self.found.get(&at)?;
        if terms.is_empty() || by < FoundBy::Creature {
            return None;
        }
        let mut kept = self.excerpts.borrow_mut();
        if let Some((seen, line)) = kept.get(&at)
            && seen.covers(clock)
        {
            return line.clone();
        }
        let find = || {
            let holds = |words: &str, term: &String| first_mark(words, term).is_some();
            let row = &self.ledger.rows[at];
            let told = |term: &&String| {
                holds(&row.name, term) || shown.iter().any(|words| holds(words, term))
            };
            let term = terms.iter().find(|term| !told(term))?;
            let line = |words: &str| {
                let one = std::slice::from_ref(term);
                holds(words, term).then(|| around(words, one))
            };
            line(&row.creatures)
                .or_else(|| line(&row.sessions))
                .or_else(|| {
                    let (_, line) = crate::sessions::folder_read::excerpt(notes?, term)?;
                    Some(line.into())
                })
        };
        let line = find();
        kept.insert(at, (clock, line.clone()));
        line
    }
}

fn first_mark(words: &str, term: &String) -> Option<usize> {
    let marks = crate::matching::marks(words, std::slice::from_ref(term));
    marks.first().map(|mark| mark.start)
}

/// The words, cut so that a narrow row shows the first match.
fn around(words: &str, terms: &[String]) -> SharedString {
    let at = terms.iter().find_map(|term| first_mark(words, term));
    at.map_or_else(
        || words.to_owned(),
        |at| crate::matching::cut_around(words, at, 90),
    )
    .into()
}

/// Why a section has no rows, and what to do.
fn nothing(ledger: &Ledger, section: Section) -> Vec<String> {
    match section {
        Section::Ready => {
            let played = "Played encounters are in History. Choose Keep in Ready to reuse one.";
            let played = ledger.played.then(|| played.to_owned());
            let new = "No ready encounters. Choose New encounter.".to_owned();
            played.into_iter().chain([new]).collect()
        }
        Section::Groups => {
            let what = "A group is a set of creatures for any fight, for example a town watch.";
            vec![what.into()]
        }
        Section::History => ledger
            .history_empty
            .map(str::to_owned)
            .into_iter()
            .collect(),
    }
}

pub(super) fn act(
    cx: &Context<SplatRoot>,
    action: ListAction,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    kit::clicked(cx, move |root: &mut SplatRoot| run(root, action.clone()))
}

fn run(root: &mut SplatRoot, action: ListAction) {
    let state = &mut root.pages.encounters.list;
    match &action {
        ListAction::Remove(note) => {
            let Some(active) = root.app.campaigns.active_campaign() else {
                return;
            };
            let plan = match note.deletion(&active) {
                Ok(plan) => plan,
                Err(why) => return root.app.encounters.acts.refuse(why),
            };
            let note = note.clone();
            root.delete_note(plan, move |root, plan| {
                if let Err(why) = root.app.encounters.remove_note(note, plan) {
                    root.app.encounters.acts.refuse(why);
                }
            });
            return;
        }
        ListAction::Rename(note) => {
            state.asked = Some(Asked::Rename {
                words: note.name.clone(),
                note: note.clone(),
                error: None,
                focus: true,
            });
            return;
        }
        ListAction::Plan(plan) => {
            let done = with_plan(root, |sessions, _, _, known| {
                let file = AddFile {
                    id: plan.encounter,
                    path: plan.path.as_str().into(),
                };
                sessions.plan_encounter(plan.session, &file, &plan.name, known)
            });
            if let Some(Err(why)) = done {
                root.app.encounters.acts.refuse(why);
            }
            return;
        }
        // The Delete key goes from row to row, and a fight in progress is more than its encounter.
        ListAction::Delete(target) => {
            let ledger = state.column.as_ref().map(|column| &column.ledger);
            let id = splat_encounters_ui::encounters::run_row_id(target);
            let row = ledger.and_then(|ledger| ledger.rows.get(ledger.row_of(&id)?));
            if let Some(row) = row.filter(|row| matches!(row.kind, RowKind::Run { .. })) {
                state.asked = Some(Asked::DeleteFight {
                    name: row.name.clone(),
                    detail: row.detail().into_owned(),
                    action,
                });
                return;
            }
        }
        _ => {}
    }
    act_now(root, action);
}

fn act_now(root: &mut SplatRoot, action: ListAction) {
    use crate::gui::pages::sessions::fight;
    fn apply(root: &mut SplatRoot, action: ListAction) {
        if let Some(active) = root.app.campaigns.active_campaign() {
            root.app.encounters.list_act(action, &active);
        }
    }
    match action {
        ListAction::Delete(target) => return delete_fight(root, target),
        ListAction::StartDraft(id) => {
            return fight::draft(root, id, false, move |root| apply(root, action));
        }
        ListAction::ContinueFight(_) => {}
        ListAction::Resume(ref target)
            if root
                .app
                .encounters
                .saved_runs()
                .at(&target.path)
                .is_some_and(|run| run.round > 0) => {}
        _ => return apply(root, action),
    }
    fight::launch(root, None, move |root, _| apply(root, action));
}

fn delete_fight(root: &mut SplatRoot, target: RunTarget) {
    let Some(active) = root.app.campaigns.active_campaign() else {
        return;
    };
    match root.app.encounters.run_deletion(&target, &active) {
        Ok(plan) => root.delete_note(plan, move |root, plan| {
            if let Err(why) = root.app.encounters.delete_run(&target, plan, &active) {
                root.app.encounters.acts.refuse(why);
            }
        }),
        Err(why) => root.app.encounters.acts.refuse(why),
    }
}

fn answer(root: &mut SplatRoot) {
    root.pages.encounters.list.refocus = true;
    match root.pages.encounters.list.asked.take() {
        Some(Asked::DeleteFight { action, .. }) => act_now(root, action),
        Some(Asked::Rename { note, words, .. }) => {
            let Some(active) = root.app.campaigns.active_campaign() else {
                return;
            };
            if let Err(why) = root.app.encounters.rename_note(&note, &words, &active) {
                root.pages.encounters.list.asked = Some(Asked::Rename {
                    note,
                    words,
                    error: Some(why),
                    focus: true,
                });
            }
        }
        None => {}
    }
}

fn question(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let close = |root: &mut SplatRoot| {
        root.pages.encounters.list.asked = None;
        root.pages.encounters.list.refocus = true;
    };
    let cancel = kit::Button::secondary("encounters-question-close", "Cancel");
    let cancel = cancel.on_click(kit::clicked(cx, close));
    let dialog = match root.pages.encounters.list.asked.as_mut()? {
        Asked::Rename {
            note,
            words,
            error,
            focus,
        } => {
            let field = kit::TextField::new("encounter-rename-name", words.clone())
                .name("New name")
                .focus_selected(std::mem::take(focus))
                .on_change(kit::on_edit(cx, |root: &mut SplatRoot, new: &str| {
                    if let Some(Asked::Rename { words, error, .. }) =
                        &mut root.pages.encounters.list.asked
                    {
                        new.clone_into(words);
                        *error = None;
                    }
                }))
                .on_enter(kit::on_act(cx, answer));
            let wrong = error
                .clone()
                .map(|why| kit::Message::new(kit::Tone::Error, why).small());
            let empty = words.trim().is_empty().then_some("Type a name.");
            let rename = kit::Button::primary("encounter-rename-save", "Rename").blocked(empty);
            kit::Dialog::new("encounter-rename", format!("Rename “{}”", note.name))
                .child(kit::field("New name", None, None, field))
                .child(kit::secondary_text(
                    "The file keeps its path. Links in session notes still lead to it.",
                ))
                .children(wrong)
                .action(cancel)
                .action(rename.on_click(kit::clicked(cx, answer)))
        }
        Asked::DeleteFight { name, detail, .. } => {
            let delete = kit::Button::destructive("encounters-delete-fight", "Delete the fight");
            kit::Dialog::new(
                "encounters-delete-question",
                format!("Delete the fight “{name}”?"),
            )
            .child(kit::body_text(detail.clone()))
            .child(kit::secondary_text(
                "This fight has not ended. Its encounter stays.",
            ))
            .action(cancel)
            .action(delete.on_click(kit::clicked(cx, answer)))
        }
    };
    let dialog = dialog.on_escape(kit::on_act(cx, close));
    Some(dialog.present(window, cx))
}

fn new_button(
    root: &SplatRoot,
    id: &'static str,
    group: bool,
    cx: &Context<SplatRoot>,
) -> kit::Button {
    let button = if group {
        let hint = "A reusable set of creatures to add to a running encounter";
        kit::Button::quiet(id, "New group").hint(hint)
    } else {
        kit::Button::secondary(id, "New encounter")
    };
    button
        .opens_form()
        .icon(icons::ADD)
        .blocked(root.app.encounters.new_blocked())
        .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
            let page = &mut root.app.encounters;
            if group {
                page.new_group()
            } else {
                page.new_encounter()
            }
        }))
}

pub(super) fn with_story<R>(
    root: &mut SplatRoot,
    tell: impl FnOnce(&mut Encounters, &Story<'_>) -> R,
) -> R {
    let next = root.app.sessions.next_sessions(&root.app.timeline);
    let sessions = &root.app.sessions;
    let (links, planned) = (|| sessions.links(), sessions.planned());
    let timeline = &root.app.timeline;
    let story = Story {
        events: timeline,
        sessions: &links,
        planned,
        next: &next,
        revision: Some((
            timeline.revision(),
            sessions.notes_revision(),
            planned.revision(),
        )),
    };
    tell(&mut root.app.encounters, &story)
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    kit::pane_step::list_home(root.pages.encounters.list.keys.focus_handle(cx), window, cx);
    root.app.encounters.listed = None;
    let body = with_story(root, |page, story| page.list_body(story));
    let reading = matches!(body, Body::Reading);
    let mut header = kit::Header::new("Encounters").count(reading.then_some("Reading encounters…"));
    // An empty page has its first acts on the page.
    if !matches!(body, Body::Empty(_)) {
        // Ctrl+N makes what the tab shown lists. The buttons keep their places.
        let group = new_button(root, "encounters-new-group", true, cx);
        header = header
            .quiet(match root.app.encounter_section {
                crate::EncounterSection::Groups => group.new_key(window, cx),
                _ => group,
            })
            .main(new_button(root, "encounters-new", false, cx));
    }
    let fixed = matches!(body, Body::Ledger(_))
        || matches!(&body, Body::Empty(issues) if issues.is_empty());
    let content = match body {
        Body::Reading => {
            let reading = kit::reading("Reading this campaign…");
            let list = &mut root.pages.encounters.list.keys;
            list.loading(reading, window, cx).into_any_element()
        }
        Body::Nothing => div().into_any_element(),
        Body::Empty(found) => {
            let first = new_button(root, "encounters-first", false, cx);
            let first = first.name("Create a first encounter").new_key(window, cx);
            let group = new_button(root, "encounters-first-group", true, cx);
            let steps = kit::empty::steps([first, group]);
            let (page, icon) = (crate::Page::Encounters, icons::ENCOUNTERS);
            let empty = crate::gui::pages::page_empty(page, icon, "No encounters yet", None, steps);
            let issues = (!found.is_empty()).then(|| issues(&found, root, cx));
            kit::v_flex()
                .children(issues)
                .child(empty)
                .into_any_element()
        }
        Body::Ledger(ledger) => ledger_body(root, ledger, window, cx),
    };
    let folder = root.app.encounters.run_folder_fault().map(|words| {
        let edit = kit::Button::quiet("edit-run-folder", "Edit run folder");
        let edit = edit.on_click(app_act(cx, |app| app.edit_run_folder()));
        let message = kit::Message::new(kit::Tone::Warning, words);
        message.action(edit).into_any_element()
    });
    let mut lines = results("encounters-list-footer", root, cx);
    lines.extend(folder);
    let pane = kit::Pane::new("encounters-list")
        .child(content)
        .messages(lines);
    let pane = if fixed { pane.fixed() } else { pane };
    let question = question(root, window, cx);
    kit::v_flex()
        .size_full()
        .child(header.draw(root.page_width(window, cx), window, cx))
        .child(div().flex_1().min_h_0().child(pane))
        .children(question)
        .into_any_element()
}

fn issues(issues: &[String], root: &SplatRoot, cx: &Context<SplatRoot>) -> Div {
    // A failed read opens the section by itself, unless the list would push the encounters away.
    let failed = root.app.encounters.read_failed();
    let id = match failed {
        true => "encounters-unread",
        false => "encounters-issues",
    };
    let count = issues.len();
    let section = kit::Section::new(id, content_issue_count(count), failed && count <= 3);
    let words = issues.iter().enumerate().map(|(at, issue)| {
        let label = kit::secondary_text(issue.clone()).w_full().min_w_0();
        let row = kit::v_flex().w_full().child(label);
        let links = kit::wrapping_row().gap_x(S);
        let id = format!("encounters-issue-{at}");
        match root.app.encounters.issue_files(issue) {
            [file] => row.child(links.children(kit::OpenFile::links(&id, file))),
            [first, second] => {
                let campaign = root.app.campaigns.active_campaign();
                let show = |file: &std::path::Path, label| {
                    let relative = campaign
                        .as_ref()
                        .and_then(|c| file.strip_prefix(&c.path).ok());
                    let name = relative.unwrap_or(file).display();
                    let action = kit::OpenFile::Show(file.to_owned());
                    kit::Link::new(name_id(format!("{id}-{label}")), label)
                        .small()
                        .name(format!("Show file: {name}"))
                        .hint(file.display().to_string())
                        .on_click(move |_, window, cx| {
                            window.dispatch_action(Box::new(action.clone()), cx)
                        })
                };
                row.child(
                    links
                        .child(show(first, "Show first file"))
                        .child(show(second, "Show second file")),
                )
            }
            _ => row,
        }
    });
    let again = kit::Button::quiet("encounters-retry", "Try again")
        .density(Density::Read)
        .hint("Read encounters and fights from disk again")
        .blocked(root.app.encounters.reload_blocked())
        .on_click(page_act(cx, |page| page.reload()));
    let section = section.warning().children(words);
    let section = section.child(kit::button::line([again]));
    div().w_full().min_w_0().pb(S).child(section)
}

fn ledger_body(
    root: &mut SplatRoot,
    ledger: Arc<Ledger>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    use crate::encounters::Reveal;
    let reveal = root.app.encounters.reveal.take();
    let returns = matches!(reveal, Some(Reveal::Visit(_)));
    let mut in_tab = |row: &ListRow| {
        root.app.encounter_section = row.section();
        row.id.clone()
    };
    let mut wanted = match reveal {
        Some(Reveal::Note(id, _)) => ledger.note(id).map(|row| row.id.clone()),
        Some(Reveal::Run(path, _)) => {
            let key = ledger.run(&path).map(|row| row.id.clone());
            if let Some(key) = &key {
                root.pages.encounters.list.details.show_log(key);
            }
            key
        }
        Some(Reveal::Row(id)) => ledger.row_of(&id).map(|at| in_tab(&ledger.rows[at])),
        Some(Reveal::Visit(row)) => ledger.listed(&row).map(in_tab),
        Some(Reveal::NoRow) => {
            let state = &mut root.pages.encounters.list;
            state.keys.reset();
            (state.chosen, state.emptied) = (Default::default(), true);
            None
        }
        None => None,
    };
    if let Some(id) = &wanted {
        let search = &root.pages.encounters.list.search;
        let found = root.app.encounters.find_rows(&ledger, search);
        if !found.keys().any(|at| ledger.rows[*at].id == *id) {
            root.pages.encounters.list.search.clear();
        }
        // The tab of the row stays. Only Back to a search still ends on the tab from before it.
        if !returns || root.pages.encounters.list.search.trim().is_empty() {
            root.app.encounter_search_origin = None;
        }
    }
    let state = &mut root.pages.encounters.list;
    let words = state.search.clone();
    let kept = state.column.as_ref();
    let was = kept.map(|kept| {
        (
            kept.section,
            kept.words.trim().is_empty(),
            kept.words != words,
        )
    });
    let (_, was_empty, typed) = was.unwrap_or((Section::Ready, true, true));
    if words.trim().is_empty() {
        if let Some(origin) = root.app.encounter_search_origin.take() {
            root.app.encounter_section = origin;
        }
    } else if was_empty && wanted.is_none() {
        root.app.encounter_search_origin = Some(root.app.encounter_section);
    }
    let section = root.app.encounter_section;
    let same = kept.is_some_and(|kept| {
        !typed && kept.section == section && Arc::ptr_eq(&kept.ledger, &ledger)
    });
    let mut moved = false;
    if !same {
        let jump = typed && wanted.is_none() && !words.trim().is_empty();
        let found = root.app.encounters.find_rows(&ledger, &words);
        let column = Column::new(Arc::clone(&ledger), words.clone(), found, section, jump);
        root.app.encounter_section = column.section;
        // The row that is chosen now went away: its neighbour takes its place, never a row of
        // another section.
        let old = state.column.as_ref();
        let old = old.filter(|old| !typed && old.section == column.section && wanted.is_none());
        let gone = old.and_then(|old| {
            let row = old.row(state.keys.active(old.lines.len())?)?;
            (column.index.row_of(&row.id).is_none()).then(|| old.after(&row.id, &column.index))
        });
        if let Some(next) = gone {
            state.keys.reset();
            state.emptied = next.is_none();
            wanted = next;
            moved = true;
        }
        state.column = Some(column);
    }
    let column = state.column.as_ref().expect("made above");
    let section = column.section;
    let focus = wanted.is_some() && !moved && !returns;
    let searched = was.is_some() && typed && !words.trim().is_empty();
    if !searched && was.is_none_or(|(old, _, typed)| typed || old != section) {
        let chosen = state.chosen[section as usize].clone();
        wanted = wanted.or(chosen);
    }
    let (list, lines) = (column.list.clone(), Rc::clone(&column.lines));
    let count = lines.len();
    let order = lines.iter().enumerate().map(|(at, line)| {
        column
            .row(at)
            .map_or_else(|| kit::RowKey::of(line), |row| kit::RowKey::of(&row.id))
    });
    let view = (section, words.trim().to_lowercase());
    let place = kit::PlaceKey::new("encounters-ledger", root.app.campaigns.active_id()).view(&view);
    root.pages.lists.measured(&place, &list, !same, order);
    let to = wanted.and_then(|id| column.index.row_of(&id));
    let (first, counts, paused) = (column.first, column.counts, column.paused.clone());
    let keys = keys(count);

    let room = root.pages.encounters.room.get();
    let width = room.unwrap_or_else(|| root.page_width(window, cx));
    let most = (width - PANEL_MIN_WIDTH)
        .min(LIST_MEASURE)
        .max(PANEL_MIN_WIDTH);
    let range = PANEL_MIN_WIDTH..most;
    let size = kit::EdgeColumn::list(kit::edge::ENCOUNTERS, (width * 0.56).min(most), range);
    let stacked = width < LEDGER_COLUMNS;
    let wide = if stacked {
        width
    } else {
        size.width(width, cx)
    };
    let figures = if wide >= PANEL_MIN_WIDTH + RATING + XP {
        Figures::Separate
    } else if section == Section::Ready {
        Figures::Stacked
    } else {
        Figures::XpOnly
    };
    let entity = cx.entity();
    let draw = move |at: usize, _: &mut Window, app: &mut gpui::App| {
        entity.update(app, |root, cx| line(root, at, figures, cx))
    };
    let name = "Encounters, groups and fights";
    let rows = keys.measured("encounters-ledger", name, root, &list, draw, cx);
    if let Some(at) = to {
        keys.set_active(root, at);
    } else if searched {
        // New words choose their first match, for Enter and for the pane beside the list.
        root.pages.encounters.list.keys.reset();
        keys.suggest(root, first, true);
    } else if let Some(at) = first.filter(|_| keys.active(root).is_none())
        && !root.pages.encounters.list.emptied
    {
        keys.set_active(root, at);
    }
    let state = &mut root.pages.encounters.list;
    if state.asked.is_none() && std::mem::take(&mut state.refocus) || focus {
        root.pages.encounters.list.keys.focus(window, cx);
    }
    let active = keys.active(root);
    let state = &mut root.pages.encounters.list;
    state.emptied &= active.is_none();
    let row = active.and_then(|at| match lines.get(at)? {
        Line::Row(at) => Some(&ledger.rows[*at]),
        _ => None,
    });
    // The DM's own choice comes back after the search.
    if !state.keys.suggested() {
        state.chosen[section as usize] = row.map(|row| row.id.clone());
    }
    root.app.encounters.listed = row.and_then(ListRow::listed);
    let details = details::pane(root, row, window, cx);
    let details = kit::target(div().size_full().child(details), "Selected encounter pane");
    let paused = paused.map(|(count, first)| {
        let show = kit::clicked(cx, move |root: &mut SplatRoot| {
            select(root, Section::Ready);
            root.pages.encounters.list.chosen[0] = Some(first.clone());
        });
        let fights = crate::design::count(count, "fight", "fights");
        let button = kit::Button::quiet("show-paused", format!("Show {fights} in progress"));
        let button = button.density(Density::Read).icon(icons::RUN);
        kit::button::flush_toolbar(button.on_click(show)).pb(S)
    });
    let left = kit::v_flex()
        .size_full()
        .child(search(&words, &keys, cx))
        .child(tabs(section, counts, cx))
        .children(paused)
        .child(div().flex_1().min_h_0().child(rows));
    let panes = if stacked {
        let rows = (Density::Scan.row() + M) * count.max(1) as f32;
        let height = Density::Read.control() * 2.0 + M + S * 2.0 + rows;
        // A repair can wrap to several lines. Give the warning and the first
        // usable row their half of the page even with just one encounter.
        let list = if ledger.issues.is_empty() {
            div().h(height)
        } else {
            div().h_full()
        };
        let list = list
            .max_h(gpui::relative(0.5))
            .flex_none()
            .child(kit::KeyList::menu_room(left));
        let details = div().flex_1().min_h_0().pt(S).child(details);
        let both = kit::v_flex().size_full().child(list);
        both.child(kit::rule()).child(details).into_any_element()
    } else {
        kit::ListDetail::new("encounters-columns", size, left)
            .detail(details)
            .into_any_element()
    };
    let probe = editor::probe(root);
    let frame = div().size_full().relative().child(probe).child(panes);
    kit::tabs::scope(frame, TABS).into_any_element()
}

fn keys(count: usize) -> kit::Keys<SplatRoot> {
    kit::Keys::new(
        count,
        10,
        |root: &mut SplatRoot| &mut root.pages.encounters.list.keys,
        |root: &mut SplatRoot| {
            let column = root.pages.encounters.list.column.as_ref();
            column
                .map(|column| Rc::clone(&column.index))
                .unwrap_or_default()
        },
        |root: &mut SplatRoot, at, _, cx| {
            let column = root.pages.encounters.list.column.as_ref();
            let Some(row) = column.and_then(|column| column.row(at)) else {
                return false;
            };
            // Keep the selected row even when it cannot resume.
            if let Some(action) = row.enter.clone() {
                run(root, action);
                cx.notify();
            }
            true
        },
    )
    .commands(|root: &mut SplatRoot, id| {
        let column = root.pages.encounters.list.column.as_ref();
        let row = column.and_then(|column| column.row(column.index.row_of(id)?));
        let Some(row) = row else { return Vec::new() };
        let mut commands: Vec<_> = row.items.iter().map(command).collect();
        commands.extend(file_commands(root, row));
        commands
    })
    .no_menus()
}

fn command(item: &RowItem) -> kit::RowCommand<SplatRoot> {
    let action = item.action.clone();
    let act = move |root: &mut SplatRoot, _: &mut Window, cx: &mut Context<SplatRoot>| {
        run(root, action.clone());
        cx.notify();
    };
    let words = SharedString::from(item.words.clone());
    let command = if item.removes {
        kit::RowCommand::keyed(kit::RowAction::Delete, words, act)
    } else if item.key == Some(ItemKey::Start) {
        kit::RowCommand::keyed(kit::RowAction::Alternate, words, act)
    } else if item.key == Some(ItemKey::Rename) {
        kit::RowCommand::keyed(kit::RowAction::Rename, words, act)
    } else {
        kit::RowCommand::menu(words, act)
    };
    command.blocked(item.key_blocked().map(str::to_owned))
}

pub(super) fn key_words(key: ItemKey) -> String {
    match key {
        ItemKey::Rename => kit::key_list::keys_of(kit::RowAction::Rename),
        ItemKey::Enter => "Enter".into(),
        ItemKey::Start => kit::key_list::keys_of(kit::RowAction::Alternate),
    }
}

/// Both the row and the details use the chosen file, never the open editor.
fn file_commands(root: &SplatRoot, row: &ListRow) -> Vec<kit::RowCommand<SplatRoot>> {
    let (RowKind::Ready { note, .. } | RowKind::Group { note, .. }) = &row.kind else {
        return Vec::new();
    };
    let Some(campaign) = root.app.campaigns.active_campaign() else {
        return Vec::new();
    };
    let mut commands = Vec::new();
    // An encounter has its own `Rename…`. The name of a group is in its editor.
    let group = matches!(row.kind, RowKind::Group { .. });
    if let Some(edit) = row.enter.clone().filter(|_| group) {
        commands.push(kit::RowCommand::rename(
            move |root: &mut SplatRoot, _, cx| {
                run(root, edit.clone());
                root.app.encounters.refocus_draft();
                cx.notify();
            },
        ));
    }
    let link = root.app.lookup.index().and_then(|index| {
        let at = index.campaign_file(campaign.id, &note.path)?;
        if let Some(file) = index.entry_file(at) {
            commands.push(kit::RowCommand::keyed(
                kit::RowAction::Beside,
                "Open in Lookup",
                move |root: &mut SplatRoot, _, cx| {
                    if let Err(why) = root.app.open_entry_file(&file) {
                        root.app.encounters.acts.refuse(why);
                    }
                    cx.notify();
                },
            ));
        }
        let (id, link) = (row.id.clone().into(), index.link_to(at));
        Some(kit::RowCommand::copy(id, link, |root: &mut SplatRoot| {
            &mut root.pages.encounters.list.keys
        }))
    });
    commands.push(link.unwrap_or_else(kit::RowCommand::unavailable_link));
    commands.extend(placement::pin_command(root, note.id));
    commands.extend(kit::OpenFile::commands(campaign.path.join(&note.path)));
    commands
}

/// The menu of a row's commands, without those that `shown` buttons give.
pub(super) fn menu(
    root: &SplatRoot,
    id: String,
    row: &ListRow,
    shown: &[&str],
    cx: &mut Context<SplatRoot>,
) -> Div {
    let items = row
        .items
        .iter()
        .filter(|item| !shown.contains(&&*item.words));
    let own = items.enumerate().map(|(at, item)| {
        let id = match &item.action {
            ListAction::Plan(plan) => format!("plan-in-{}", plan.session).into(),
            _ => item.words.clone(),
        };
        let menu = kit::MenuItem::keyed(id, item.words.clone())
            .blocked(item.blocked.clone())
            .on_click(act(cx, item.action.clone()));
        let menu = match item.key {
            Some(key) => menu.key(key_words(key)),
            None => menu,
        };
        let menu = match (item.removes, at) {
            (true, 0) => menu.removal(),
            (true, _) => menu.removal().rule_before(),
            _ => menu,
        };
        (command(item).place, menu)
    });
    let files = file_commands(root, row)
        .into_iter()
        .map(|item| (item.place, item.into_item(&row.id, cx)));
    let items = kit::key_list::in_order(own.chain(files));
    row_menu(name_id(id), &row.name, items)
}

fn select(root: &mut SplatRoot, section: Section) {
    root.app.show_encounter_tab(section);
    root.pages.encounters.list.emptied = false;
    root.pages.encounters.list.keys.reset();
}

fn tabs(section: Section, counts: [usize; 3], cx: &mut Context<SplatRoot>) -> Div {
    let label = |(section, count): (Section, usize)| {
        let name = section.label();
        let count = (count > 0).then(|| format!(" {}", crate::design::grouped_number(count)));
        (name, format!("{name}{}", count.unwrap_or_default()))
    };
    let choices = SECTIONS.into_iter().zip(counts).map(label);
    let choose = |root: &mut SplatRoot, at: &usize| select(root, SECTIONS[*at]);
    let tabs = kit::Segmented::keyed(TABS, choices, section as usize);
    let tabs = tabs.on_select(kit::on_edit(cx, choose));
    kit::v_flex().pt(S).pb(S).child(tabs).child(kit::rule())
}

const SEARCH: &str = "encounters-list-search";

fn search(words: &str, keys: &kit::Keys<SplatRoot>, cx: &mut Context<SplatRoot>) -> Div {
    let field = kit::TextField::search_for(
        SEARCH,
        words.to_owned(),
        "Search encounters, groups and fights by name",
        "Find by name, creature, session or note…",
        cx,
        |root: &mut SplatRoot, words| {
            words.clone_into(&mut root.pages.encounters.list.search);
        },
    )
    .clearable("encounters-list-search-clear", "Clear encounter search");
    div().pb(M).child(keys.field(field, cx))
}

fn column_names(section: Section, figures: Figures) -> Div {
    let label = |words| kit::text(Type::Label, colors().muted, words);
    let (first, last, buttons) = match section {
        Section::Groups => ("Group", "Members", 2.0),
        _ => ("Encounter", "Difficulty", 3.0),
    };
    let xp = (figures != Figures::Stacked).then(|| label("XP").w(XP).text_right());
    let last = (figures != Figures::XpOnly).then(|| label(last).w(RATING).text_right());
    kit::h_flex()
        .px(S)
        .pb(XS)
        .gap(S)
        .child(label(first).flex_1())
        .children(xp)
        .children(last)
        .child(div().w((kit::IconButton::SIZE + S) * buttons - S))
}

fn line(
    root: &mut SplatRoot,
    at: usize,
    figures: Figures,
    cx: &mut Context<SplatRoot>,
) -> kit::list::Item {
    use kit::list::Item;
    let Some(column) = &root.pages.encounters.list.column else {
        return Item::heading(div());
    };
    let ledger = Arc::clone(&column.ledger);
    let terms = crate::matching::search_terms(&column.words);
    let place = match column.lines.get(at) {
        None => return Item::heading(div()),
        Some(Line::Issues) => return Item::heading(issues(&ledger.issues, root, cx)),
        Some(Line::Heading { title, count }) => {
            return Item::heading(kit::group_heading(title, *count, at == 0));
        }
        Some(Line::Words(words)) => return Item::heading(kit::secondary_text(words.clone())),
        Some(Line::NoMatches(words)) => {
            let things = ["ready encounters", "groups", "fights"][column.section as usize];
            return Item::heading(kit::NoMatches::new(SEARCH, things, words));
        }
        Some(Line::Columns) => return Item::heading(column_names(column.section, figures)),
        Some(Line::NewGroup) => {
            let new = new_button(root, "encounters-tab-group", true, cx);
            let new = new.name("Create a first group");
            return Item::heading(kit::button::flush_line([new]));
        }
        Some(Line::Divider) => return Item::heading(div().pt(S).pb(L).child(kit::rule())),
        Some(Line::Row(place)) => *place,
    };
    let row = &ledger.rows[place];
    if let RowKind::Unread(file) = &row.kind {
        // The link is taller than its line: it stays clear of the next row.
        let message = div().py(LINE_GAP).child(unread_file(file));
        return Item::heading(message);
    }
    let c = colors();
    let keys = keys(column.lines.len());
    let chosen = root.pages.encounters.list.keys.active(column.lines.len()) == Some(at);
    let icon = |id: String, icon, words: String, blocked: Option<String>, action, cx: &mut _| {
        kit::IconButton::new(name_id(id), icon, words)
            .blocked(blocked)
            .on_click(act(cx, action))
    };
    let number = |words: Option<&str>| {
        let words = words.unwrap_or("—").to_owned();
        kit::text(Type::Body, c.muted, words)
            .text_right()
            .flex_none()
    };
    let small = |words: &str| {
        let line = around(words, &terms);
        kit::marked(Type::Small, c.muted, line, &terms)
    };
    let title = kit::text::lines(Type::Body, c.text, row.name.clone(), 2);
    let (description, clock) = row.detail_with_clock();
    let shown: &[&str] = match &row.kind {
        RowKind::Draft { summary, .. } => &[summary],
        RowKind::Ready { planned, .. } => &[&description, planned.as_deref().unwrap_or_default()],
        RowKind::Group { .. } => &[&row.creatures],
        _ => &[&description],
    };
    let notes = root.app.encounters.row_notes(row);
    let excerpt = column.excerpt(place, shown, clock, &terms, notes);
    let facts = kit::v_flex().flex_1().min_w_0().py(XS).child(title);
    let facts = facts.children(excerpt.as_deref().map(small));
    let path = row.id.split_once(':').map_or("", |(_, path)| path);
    let mut content = Vec::new();
    let mut buttons = Vec::new();
    match &row.kind {
        RowKind::Unread(_) => {}
        RowKind::Draft { id, group, summary } => {
            let kind = if *group {
                "Unsaved group"
            } else {
                "Unsaved encounter"
            };
            let show = kit::Link::new(name_id(format!("resume-draft:{id}")), "Show")
                .name(format!("Show {}", row.name))
                .on_click(act(cx, ListAction::Draft(*id)));
            let held = kit::pane_step::held_row(kind, &row.name, show);
            let warning = (description != "Draft").then(|| small(&description));
            content.push(
                kit::v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(held)
                    .children(warning)
                    .child(small(summary))
                    .children(excerpt.as_deref().map(small))
                    .into_any_element(),
            );
        }
        RowKind::Run {
            encounter,
            target,
            blocked,
            ..
        } => {
            let detail = detail_line(&description, true);
            let detail = detail
                .id(("run-detail", at))
                .with_tooltip(description.into_owned());
            content.push(facts.child(detail).into_any_element());
            let file = target.path.display();
            buttons.push(details::open_state(row, "resume", cx).unwrap_or_else(|| {
                let words = format!("{RESUME_FIGHT} for {}", row.name);
                let resume = ListAction::Resume(target.clone());
                let id = format!("resume:{file}");
                icon(id, icons::RUN, words, blocked.clone(), resume, cx).into_any_element()
            }));
            // Its place stays when the note is gone, so each act stands under the same one.
            buttons.push(match encounter {
                Some(path) => {
                    let words = format!("Edit {}", row.name);
                    let edit = ListAction::Edit(path.clone());
                    let id = format!("edit:{file}");
                    icon(id, icons::EDIT, words, None, edit, cx).into_any_element()
                }
                None => {
                    let place = div().w(kit::IconButton::SIZE).flex_none();
                    place.into_any_element()
                }
            });
        }
        RowKind::Ready {
            context,
            budgets,
            xp,
            difficulty,
            planned,
            ..
        } => {
            let mut full = format!("{} · {}", row.name, description);
            for more in [
                Some(context).filter(|words| words.as_str() != description.as_ref()),
                planned.as_ref(),
            ] {
                full.extend(more.map(|words| format!(" · {words}")));
            }
            let facts = facts.child(small(&description));
            let facts = facts.children(planned.as_deref().map(small));
            let facts = facts.id(("ready-detail", at)).with_tooltip(full);
            content.push(facts.into_any_element());
            let rating = if figures == Figures::Stacked {
                // A short rating leaves the roster the same room it has beside XP alone.
                kit::v_flex()
                    .min_w(XP)
                    .max_w(RATING)
                    .flex_none()
                    .items_end()
                    .child(number(*difficulty))
                    .children(xp.map(|xp| {
                        kit::secondary_text(crate::encounters::xp_words(xp)).text_right()
                    }))
            } else {
                let xp = xp.map(crate::encounter_run::grouped_number);
                content.push(number(xp.as_deref()).w(XP).into_any_element());
                number(*difficulty).w(RATING)
            }
            .id(("ledger-rating", at));
            content.push(match budgets {
                Some(budgets) => rating.with_tooltip(budgets.clone()).into_any_element(),
                None => rating.into_any_element(),
            });
            let words = format!("Start fight for {}", row.name);
            let start = ListAction::Run(path.to_owned());
            let id = format!("ready-start:{path}");
            let start = icon(id, icons::RUN, words, row.start_blocked(), start, cx);
            let words = format!("Edit {}", row.name);
            let edit = ListAction::Edit(path.to_owned());
            let edit = icon(format!("edit:{path}"), icons::EDIT, words, None, edit, cx);
            buttons.push(start.into_any_element());
            buttons.push(edit.into_any_element());
        }
        RowKind::Group {
            xp,
            members,
            warning,
            ..
        } => {
            let warning = warning.map(|words| {
                kit::h_flex()
                    .gap(XS)
                    .child(kit::icon(icons::WARN, Type::Small, c.result.warning))
                    .child(kit::text(Type::Small, c.result.warning, words))
            });
            let facts = facts.child(small(&row.creatures)).children(warning);
            content.push(facts.into_any_element());
            content.push(number(xp.as_deref()).w(XP).into_any_element());
            if figures == Figures::Separate {
                content.push(number(Some(members)).w(RATING).into_any_element());
            }
            let words = format!("Edit group {}", row.name);
            let edit = ListAction::OpenGroup(path.to_owned());
            let id = format!("edit-group:{path}");
            buttons.push(icon(id, icons::EDIT, words, None, edit, cx).into_any_element());
        }
        RowKind::Past { target, .. } => {
            let runs = root.app.encounters.saved_files();
            let detail = if target.id.is_some_and(|id| runs.duplicate_on_disk(id)) {
                detail_line(&description, false)
            } else {
                small(&description)
            };
            content.push(facts.child(detail).into_any_element());
        }
    }
    if !matches!(row.kind, RowKind::Draft { .. }) {
        buttons.push(menu(root, format!("menu:{path}"), row, &[], cx).into_any_element());
        let id = name_id(format!("row-buttons:{path}"));
        let buttons = kit::h_flex().id(id).gap(S).children(buttons);
        content.push(keys.row_buttons(at, buttons, cx).into_any_element());
    }
    kit::Row::new(("encounters-item", at), format!("Select {}", row.name))
        .listed(keys.listed())
        .height(Density::Scan.row().max(MIN_TARGET) + M)
        .grows()
        .selected(chosen)
        .on_click(cx.listener(move |root: &mut SplatRoot, press, window, cx| {
            keys.choose(root, at, press, window, cx);
            cx.notify();
        }))
        .children(content)
        .into()
}

fn unread_file(file: &crate::encounter_run::UnreadRunFile) -> kit::Message {
    let id = |part: &'static str| {
        ElementId::NamedChild(Arc::new(ElementId::Path(file.path.clone())), part.into())
    };
    let message = kit::Message::new(kit::Tone::Error, SharedString::from(file.words.clone()))
        .small()
        .whole(id("words"), SharedString::from(file.detail.clone()));
    message.action(kit::OpenFile::Show(file.path.to_path_buf()).link(id("show")))
}
