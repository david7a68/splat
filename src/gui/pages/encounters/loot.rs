//! One compact loot list for the encounter and each creature. Only accepted lines
//! go into the draft. A table preview and an item search belong to one list.
pub(super) mod items;
mod tables;

use super::common::reason;
use crate::gui::theme::{Density, L, S, XS, XXL, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{Context, Div, ElementId, IntoElement, ParentElement, Styled, div};
use splat_content::content::creature_filter::{Facet, Filter};
use splat_content::content::loot::{Loot, MAX_ROLLS, SEPARATOR, parts};
use splat_content::recovery::Drafts;
use splat_encounters_ui::encounters::Encounters;
use splat_encounters_ui::encounters::model::{
    ChangeEdit, ChangesOf, DraftChoices, KeyWatch, PendingChoice, encounter_loot_key,
};
use splat_encounters_ui::loot_editor::{self, Catalogue, Mode, Search};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use uuid::Uuid;

const QUICK_SUGGESTIONS: usize = 6;

struct Undo {
    before: Vec<String>,
    after: Vec<String>,
    message: String,
    action: &'static str,
    at: usize,
    removed: usize,
    added: usize,
    removed_count: Option<String>,
    removed_edit: Option<u32>,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct LootState {
    #[serde(skip)]
    pub(super) draft: KeyWatch,
    #[serde(skip)]
    search: Search,
    mode: Mode,
    #[serde(default, skip_serializing_if = "tables::Tables::idle")]
    tables: tables::Tables,
    add: String,
    filter: Filter,
    item_page: usize,
    quantity: Option<u32>,
    highlight: Option<String>,
    #[serde(skip)]
    reveal_item: std::cell::Cell<bool>,
    /// Recovery and Undo can leave an empty description while another row is edited.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    edits: BTreeMap<usize, u32>,
    #[serde(rename = "editing", skip_serializing)]
    old_edit: Option<(usize, u32)>,
    #[serde(skip)]
    focus_edit: std::cell::Cell<Option<usize>>,
    /// The active field can show a valid quantity with its original spacing.
    /// The line or its description edit holds the number. Recover unfinished words separately.
    #[serde(skip_serializing)]
    count: Option<(usize, String)>,
    #[serde(skip)]
    before_count: Option<(String, u32)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    invalid_counts: BTreeMap<usize, String>,
    #[serde(skip)]
    undo: Option<Undo>,
    #[serde(skip)]
    reason: Option<String>,
    cell: Option<Vec<String>>,
}
impl LootState {
    #[cfg(test)]
    pub(super) fn highlighted_item(&self) -> Option<String> {
        self.highlight.clone()
    }

    /// Earlier drafts kept a single description and the focused count field.
    fn restore_edits(&mut self, encounter: &[String]) {
        self.edits.extend(self.old_edit.take());
        if let Some((row, words)) = self.count.take()
            && let Some(line) = self.cell.as_deref().unwrap_or(encounter).get(row)
        {
            if let Some(n) = valid_count(&words, count_limit(&Loot::parse(line))) {
                // A blank description has no quantity prefix. Its focused count is newer.
                if line.trim().is_empty() {
                    self.edits.insert(row, n);
                }
            } else {
                self.invalid_counts.insert(row, words);
            }
        }
    }

    // Quick and Add item share the description. Either can submit it as plain text.
    fn item_pending(&self) -> bool {
        !self.add.is_empty() || self.quantity.is_some()
    }

    fn clear_item(&mut self) {
        self.add.clear();
        self.quantity = None;
        self.highlight = None;
        self.item_page = 0;
        self.reason = None;
    }

    pub(super) fn pending(&self) -> bool {
        self.item_pending()
            || !self.invalid_counts.is_empty()
            || !self.edits.is_empty()
            || !self.tables.idle()
    }

    pub(super) fn review(&mut self) {
        if !self.invalid_counts.is_empty() || !self.edits.is_empty() {
            self.show(Mode::Quick);
        } else if !self.tables.idle() && !self.item_pending() {
            self.show(Mode::Tables);
        } else if self.mode != Mode::Quick {
            self.show(Mode::Items);
        }
    }

    fn finish_count(&mut self, at: usize) {
        if self.count.take_if(|(row, _)| *row == at).is_some() {
            self.before_count = None;
        }
    }

    /// Existing rows after a removal, a roll replacement or Undo keep their own edits.
    fn splice_rows(&mut self, at: usize, removed: usize, added: usize) {
        fn move_rows<T>(
            rows: &mut BTreeMap<usize, T>,
            at: usize,
            shifted: impl Fn(usize) -> Option<usize>,
        ) {
            for (row, value) in rows.split_off(&at) {
                if let Some(next) = shifted(row) {
                    rows.insert(next, value);
                }
            }
        }

        self.count = None;
        self.before_count = None;
        // Two rows can have identical words. Move each draft with its own row.
        let shifted = |row: usize| {
            if row < at {
                Some(row)
            } else if row < at + removed {
                None
            } else {
                Some(row - removed + added)
            }
        };
        self.focus_edit.set(self.focus_edit.get().and_then(shifted));
        if let Some((row, _)) = &mut self.tables.replace {
            if let Some(next) = shifted(*row) {
                *row = next;
            } else {
                self.tables.finish();
            }
        }
        move_rows(&mut self.edits, at, shifted);
        move_rows(&mut self.invalid_counts, at, shifted);
    }

    fn show(&mut self, mode: Mode) {
        self.tables.stop_browsing();
        self.mode = mode;
        self.reason = None;
        self.highlight = None;
    }

    pub(super) fn close_picker(&mut self) {
        self.show(Mode::Quick);
    }
}

/// While the encounter is closed, only its roll is kept. Reopening reads fresh
/// campaign data. A replacement needs the same list it was reviewed against.
#[derive(Default)]
pub(super) struct Rolls {
    draft_editor: splat_content::recovery::Editor,
    pub(super) campaign: Option<Uuid>,
    open: Option<(Uuid, Uuid)>,
    waiting: BTreeMap<Uuid, tables::Tables>,
}

impl Rolls {
    pub(super) fn follow(&mut self, page: &Encounters, lists: &mut HashMap<String, LootState>) {
        let open = page.open_encounter().zip(page.editor_key());
        if self.open == open {
            return;
        }
        if let Some((owner, old)) = self.open
            && open.is_none_or(|(id, _)| id != owner)
            && let Some(list) = lists.get_mut(&encounter_loot_key(old))
            && !list.draft.alive()
            && !list.tables.idle()
        {
            self.waiting.insert(owner, std::mem::take(&mut list.tables));
        }
        self.open = open;
        if let Some((owner, key)) = open
            && let Some(mut tables) = self.waiting.remove(&owner)
        {
            let list = lists.entry(encounter_loot_key(key)).or_default();
            list.draft = page.loot_watch(None);
            if tables.replace.is_some() && tables.reviewed.as_deref() != Some(page.encounter_loot())
            {
                tables.replace = None;
                list.reason =
                    Some("The loot changed. Review this roll before adding it as new loot.".into());
            }
            list.tables = tables;
            list.mode = Mode::Tables;
        }
    }
}

/// A preview or a half-written line can be the editor's only change.
pub(super) fn recover(
    lists: &mut HashMap<String, LootState>,
    rolls: &mut Rolls,
    page: &Encounters,
    drafts: &mut Drafts,
) -> DraftChoices {
    if rolls.campaign != drafts.campaign() {
        *rolls = Rolls {
            campaign: drafts.campaign(),
            ..Rolls::default()
        };
    }
    let (waiting, waiting_work) = drafts.claim(
        &rolls.draft_editor,
        splat_content::recovery::Kind::ENCOUNTER_LOOT_ROLLS,
    );
    if let Some(restored) = waiting_work {
        rolls.waiting = restored;
        rolls.open = None;
    }
    rolls.follow(page, lists);
    waiting.changes(drafts, !rolls.waiting.is_empty(), || &rolls.waiting);
    let (loot, restored) = drafts.claim::<BTreeMap<String, LootState>>(
        &rolls.draft_editor,
        splat_content::recovery::Kind::LOOT,
    );
    if restored.is_none() && !lists.values().any(LootState::pending) {
        loot.resolved(drafts);
        return DraftChoices::None;
    }
    let owners = page.loot_watches();
    if let Some(restored) = restored {
        for (key, mut list) in restored {
            if let Some(owner) = owners.get(&key) {
                list.restore_edits(page.encounter_loot());
                list.draft = owner.clone();
                lists.entry(key).or_insert(list);
            }
        }
    }
    let active: BTreeMap<_, _> = lists
        .iter()
        .filter(|(key, list)| list.pending() && owners.contains_key(*key))
        .collect();
    let choices = match active.len() {
        0 => DraftChoices::None,
        1 if rolls.open.is_some_and(|(_, key)| {
            active.get(&encounter_loot_key(key)).is_some_and(|list| {
                !list.tables.idle()
                    && !list.item_pending()
                    && list.invalid_counts.is_empty()
                    && list.edits.is_empty()
            })
        }) =>
        {
            DraftChoices::Preview
        }
        _ => DraftChoices::Editing(PendingChoice::Loot),
    };
    loot.changes(drafts, !active.is_empty(), || active);
    choices
}

/// Whose loot a list edits.
#[derive(Clone)]
pub(super) enum LootOwner {
    /// The open encounter's `## Loot` list.
    Encounter,
    /// One creature's Changes: one cell.
    Changes(ChangesOf),
}

impl LootOwner {
    fn one_cell(&self) -> bool {
        matches!(self, Self::Changes(_))
    }
}

/// The list's lines now: the encounter's, or a creature's cell as the DM typed it.
fn shown_lines(state: &LootState, owner: &LootOwner, stored: Vec<String>) -> Vec<String> {
    match owner {
        LootOwner::Encounter => stored,
        LootOwner::Changes(_) => {
            let now = parts(&stored.join(";"));
            state
                .cell
                .clone()
                .filter(|kept| parts(&kept.join(";")) == now)
                .unwrap_or(now)
        }
    }
}

/// Every action carries the owner and the draft lines that the DM saw.
#[derive(Clone)]
struct List {
    key: String,
    owner: LootOwner,
    lines: Arc<Vec<String>>,
    /// Size to the open editor, not the whole window or a fixed number of rows.
    page: usize,
}

impl List {
    fn id(&self, part: &str) -> ElementId {
        ElementId::Name(format!("loot-{part}:{}", self.key).into())
    }

    fn state<'a>(&self, root: &'a mut SplatRoot) -> &'a mut LootState {
        root.pages
            .encounters
            .loot
            .entry(self.key.clone())
            .or_insert_with(|| LootState {
                draft: root.app.encounters.loot_watch(match &self.owner {
                    LootOwner::Encounter => None,
                    LootOwner::Changes(of) => Some(of),
                }),
                ..Default::default()
            })
    }

    fn update(&self, act: impl Fn(&mut LootState) + 'static) -> impl Fn(&mut SplatRoot) + 'static {
        let list = self.clone();
        move |root| act(list.state(root))
    }

    fn change(&self, root: &mut SplatRoot, act: impl FnOnce(&mut Vec<String>, &mut LootState)) {
        let state = self.state(root);
        let mut lines = (*self.lines).clone();
        act(&mut lines, state);
        state.tables.reviewed = state.tables.replace.as_ref().map(|_| lines.clone());
        if lines != *self.lines {
            if state.undo.as_ref().is_some_and(|undo| undo.after != lines) {
                state.undo = None;
            }
            if state.tables.replace.is_some() && state.tables.target(&lines).is_none() {
                state.tables.finish();
            }
            match &self.owner {
                LootOwner::Encounter => root.app.encounters.edit_draft(|draft| draft.loot(lines)),
                LootOwner::Changes(of) => {
                    let joined = parts(&lines.join(";")).join("; ");
                    state.cell = Some(lines);
                    root.app
                        .encounters
                        .edit_changes(of, ChangeEdit::Loot((!joined.is_empty()).then_some(joined)));
                }
            }
        }
    }

    fn add(
        &self,
        lines: &mut Vec<String>,
        state: &mut LootState,
        rewards: Vec<String>,
        replace: Option<usize>,
    ) -> bool {
        if rewards.is_empty() {
            return false;
        }
        if self.owner.one_cell() && rewards.iter().any(|line| line.contains(SEPARATOR)) {
            state.reason = Some(loot_editor::NO_SEPARATOR.into());
            return false;
        }
        let before = lines.clone();
        let at = replace.unwrap_or(lines.len());
        let removed = usize::from(replace.is_some());
        let added = rewards.len();
        if let Some(at) = replace {
            if state.invalid_counts.contains_key(&at) {
                state.reason = Some("Correct the roll count first.".into());
                return false;
            }
            if state.tables.target(lines) != Some(at) {
                state.reason = Some("The loot changed. Choose the roll again.".into());
                return false;
            }
            lines.splice(at..=at, rewards);
        } else {
            lines.extend(rewards);
        }
        if *lines != before {
            let (message, action) = if replace.is_some() {
                ("Updated the roll.".to_owned(), "Undo change loot")
            } else {
                (
                    if added == 1 {
                        format!("Added “{}” to loot.", loot_editor::plain(&lines[at]))
                    } else {
                        format!("Added {added} rewards to loot.")
                    },
                    "Undo add loot",
                )
            };
            state.splice_rows(at, removed, added);
            state.undo = Some(Undo {
                before,
                after: lines.clone(),
                message,
                action,
                at,
                removed,
                added,
                removed_count: None,
                removed_edit: None,
            });
        }
        state.reason = None;
        true
    }

    fn pages(
        &self,
        kind: &str,
        start: usize,
        len: usize,
        set: fn(&mut LootState, usize),
        cx: &mut Context<SplatRoot>,
    ) -> Div {
        let mut row = kit::h_flex().gap(S);
        let page = self.page;
        if len > page {
            for (label, icon, target) in [
                ("Previous", icons::PREVIOUS, start.checked_sub(page)),
                (
                    "Next",
                    icons::NEXT,
                    (start + page < len).then_some(start + page),
                ),
            ] {
                if label == "Next" {
                    row = row.child(kit::secondary_text(format!(
                        "{}–{} of {len}",
                        start + 1,
                        (start + page).min(len)
                    )));
                }
                row = row.child(
                    kit::IconButton::new(
                        self.id(&format!("{kind}:{label}")),
                        icon,
                        format!("{label} {kind}"),
                    )
                    .blocked(target.is_none().then_some(if label == "Next" {
                        "This is the last page."
                    } else {
                        "This is the first page."
                    }))
                    .on_click(kit::clicked(
                        cx,
                        self.update(move |s| {
                            if let Some(at) = target {
                                set(s, at)
                            }
                        }),
                    )),
                );
            }
        }
        row
    }
}

fn count_limit(line: &Loot) -> u32 {
    match line {
        Loot::Roll { .. } => MAX_ROLLS,
        Loot::Text(_) => loot_editor::MAX_QTY,
    }
}

fn valid_count(words: &str, max: u32) -> Option<u32> {
    words.trim().parse().ok().filter(|n| (1..=max).contains(n))
}

fn page_start(start: usize, len: usize, page: usize) -> usize {
    start.min(len.saturating_sub(1)) / page * page
}

pub(super) struct LootList {
    pub rows: Div,
    pub picker: Option<kit::Pane>,
    pub receipt: Option<gpui::AnyElement>,
}

pub(super) fn list(
    root: &SplatRoot,
    key: String,
    name: String,
    stored: Vec<String>,
    owner: LootOwner,
    beside: bool,
    cx: &mut Context<SplatRoot>,
) -> LootList {
    let empty = LootState::default();
    let state = root.pages.encounters.loot.get(&key).unwrap_or(&empty);
    let catalog = loot_editor::catalogue(&root.ctx);
    let lines = Arc::new(shown_lines(state, &owner, stored));
    let list = List {
        key,
        owner,
        lines: lines.clone(),
        page: ((root.pages.encounters.body_height.get() - Density::Read.control() * 7.0)
            / (Density::Read.row() + S))
            .max(4.0) as usize,
    };
    let scope = kit::UndoScope::new(list.id("list"));
    let mut actions = kit::wrapping_row().gap(XS);
    let roll = if state.mode != Mode::Tables && !state.tables.idle() {
        ("Review roll", format!("Review roll for {name}"))
    } else {
        ("Roll on a table…", format!("Roll on a table for {name}"))
    };
    let item = if state.mode != Mode::Items
        && (state.quantity.is_some() || (state.mode == Mode::Tables && state.item_pending()))
    {
        ("Review item", format!("Review item for {name}"))
    } else {
        ("Add item…", format!("Add item to {name}"))
    };
    for (part, (label, action), icon, mode) in [
        ("generate", roll, icons::DICE, Mode::Tables),
        ("items", item, icons::ADD, Mode::Items),
    ] {
        let button = kit::Button::secondary(list.id(part), label)
            .icon(icon)
            .density(Density::Read)
            .selected(state.mode == mode)
            .name(action)
            .on_click(kit::clicked(
                cx,
                list.update(move |s| {
                    s.show(if s.mode == mode { Mode::Quick } else { mode });
                }),
            ));
        actions = actions.child(button);
    }
    let heading = kit::wrapping_row()
        .items_center()
        .gap(S)
        .child(kit::label("Loot", lines.len()))
        .child(actions);
    let mut body = scope.column().gap(XS).child(heading);
    if root.pages.encounters.review_choice.as_deref() == Some(list.key.as_str()) {
        body = body.child(kit::reveal::reveal(kit::reveal::Align::Top));
    }
    if !list.owner.one_cell() {
        body = body.child(kit::help(
            "For loot carried by one creature, edit its roster row.",
        ));
    }
    for (at, line) in lines.iter().enumerate() {
        body = body.child(list.row(&name, at, line, state, catalog.as_deref(), cx));
    }
    let result = state
        .undo
        .as_ref()
        .filter(|undo| undo.after == *lines)
        .map(|undo| {
            let target = list.clone();
            let press = cx.listener(move |root: &mut SplatRoot, _: &(), _, cx| {
                target.change(root, |lines, state| {
                    if let Some(undo) = state.undo.take()
                        && undo.after == *lines
                    {
                        state.splice_rows(undo.at, undo.added, undo.removed);
                        if let Some(words) = undo.removed_count {
                            state.invalid_counts.insert(undo.at, words);
                        }
                        if let Some(qty) = undo.removed_edit {
                            state.edits.insert(undo.at, qty);
                        }
                        *lines = undo.before;
                    }
                });
                cx.notify();
            });
            kit::Message::new(kit::Tone::Success, undo.message.clone())
                .small()
                .action(kit::Undo::new(
                    &scope,
                    None,
                    kit::Button::quiet(list.id("undo"), "Undo")
                        .name(undo.action)
                        .hint(undo.action)
                        .density(Density::Read),
                    move |window, cx| press(&(), window, cx),
                ))
                .into_any_element()
        });
    // Creature loot stays with its row. Only the encounter receipt goes to the footer.
    let (local, receipt) = if list.owner.one_cell() {
        (result, None)
    } else {
        (None, result)
    };
    let (mut picker, pager) = match state.mode {
        Mode::Tables => (
            match &catalog {
                Some(catalog) => list.tables(root, state, catalog, cx),
                None => div().child(kit::help("Reading roll tables…")),
            },
            None,
        ),
        Mode::Quick | Mode::Items => list.items(&name, state, catalog.as_deref(), cx),
    };
    if let Some(words) = &state.reason {
        picker = picker.child(reason(words.clone()));
    }
    if !beside || state.mode == Mode::Quick {
        return LootList {
            rows: body.child(picker).children(pager).children(local),
            picker: None,
            receipt,
        };
    }
    body = body.child(
        kit::TextField::new(list.id("quick-mirror"), state.add.clone())
            .name("Quick loot")
            .search()
            .placeholder("Find an item or type your own…")
            .disabled(true),
    );
    let title = if state.mode == Mode::Tables {
        "Roll on a table"
    } else {
        "Add item"
    };
    let header = kit::wrapping_row()
        .items_center()
        .justify_between()
        .gap(S)
        .child(kit::text(
            crate::gui::theme::Type::Section,
            colors().text,
            title,
        ))
        .child(
            kit::Button::quiet(list.id("close"), "Participants")
                .icon(icons::HISTORY_BACK)
                .name("Back to participants")
                .on_click(kit::clicked(cx, list.update(LootState::close_picker))),
        );
    let pane = kit::Pane::form(list.id("picker"), &scope)
        .header(header.pb(S))
        .child(picker);
    let pane = match pager {
        Some(pager) => pane.footer(pager),
        None => pane,
    };
    LootList {
        rows: body.children(local),
        picker: Some(pane),
        receipt,
    }
}

impl List {
    fn row(
        &self,
        name: &str,
        at: usize,
        line: &str,
        state: &LootState,
        catalog: Option<&Catalogue>,
        cx: &mut Context<SplatRoot>,
    ) -> Div {
        let row_name = format!("{name} loot line {}", at + 1);
        let mut row = kit::h_flex().gap(S).min_h(Density::Read.control());
        let mut below = None;
        let parsed = Loot::parse(line);
        let edit = state.edits.get(&at).copied();
        let editing = edit.is_some();
        let (qty, reward) = match edit {
            Some(n) if n == 1 || line.trim().is_empty() => (n, line.to_owned()),
            _ => {
                let reward = loot_editor::Reward::parse(line);
                (reward.count, reward.line(1))
            }
        };
        let max = count_limit(&parsed);
        let (count, label) = match &parsed {
            Loot::Roll { times, key } => (*times, format!("Rolls on {key}, {row_name}")),
            Loot::Text(_) => (qty, format!("Quantity for {row_name}")),
        };
        let shown_count = state
            .count
            .as_ref()
            .filter(|(i, _)| *i == at)
            .map(|(_, words)| words)
            .or_else(|| state.invalid_counts.get(&at))
            .cloned()
            .unwrap_or_else(|| count.to_string());
        let invalid = valid_count(&shown_count, max).is_none();
        let target = self.clone();
        let change = move |root: &mut SplatRoot, words: &str| {
            target.change(root, |lines, s| {
                let Some(line) = lines.get_mut(at) else {
                    return;
                };
                // Never save the valid prefix of an invalid number (2 in 25).
                let Some(n) = valid_count(words, max) else {
                    if let Some((before, original)) = s.before_count.take() {
                        *line = before;
                        if editing {
                            s.edits.insert(at, original);
                        }
                    }
                    s.count = None;
                    s.invalid_counts.insert(at, words.to_owned());
                    return;
                };
                s.invalid_counts.remove(&at);
                s.count = Some((at, words.to_owned()));
                s.before_count.get_or_insert_with(|| (line.clone(), qty));
                // A recovered blank description cannot carry the quantity in its text.
                if editing {
                    s.edits.insert(at, n);
                }
                *line = match Loot::parse(line) {
                    Loot::Roll { key, .. } => Loot::Roll { times: n, key }.line(),
                    Loot::Text(_) => loot_editor::Reward::parse(line).line(n),
                };
            })
        };
        let step = |up: bool, cx: &mut Context<SplatRoot>| {
            let (id, icon, action, next) = if up {
                (
                    "more",
                    icons::ADD,
                    "Increase",
                    count.checked_add(1).filter(|n| *n <= max),
                )
            } else {
                (
                    "less",
                    icons::SUBTRACT,
                    "Decrease",
                    count.checked_sub(1).filter(|n| *n > 0),
                )
            };
            let change = change.clone();
            let list = self.clone();
            kit::IconButton::new(
                self.id(&format!("count-{id}:{at}")),
                icon,
                format!("{action} {label}"),
            )
            .blocked(if invalid {
                Some("Correct the quantity first.")
            } else {
                next.is_none().then_some("Quantity limit reached.")
            })
            .on_click(kit::clicked(cx, move |root| {
                if let Some(n) = next {
                    change(root, &n.to_string());
                    list.state(root).finish_count(at);
                }
            }))
        };
        let less = step(false, cx);
        let more = step(true, cx);
        row = row.child(
            kit::h_flex()
                .gap(XS)
                .child(less)
                .child(
                    kit::TextField::new(self.id(&format!("count:{at}")), shown_count)
                        .name(label)
                        .width(XXL + L)
                        .on_change(kit::on_edit(cx, change))
                        .on_blur(super::editor::on_key(
                            cx,
                            self.update(move |s| s.finish_count(at)),
                        ))
                        .on_escape(super::editor::on_key(
                            cx,
                            self.update(move |s| {
                                s.finish_count(at);
                                s.invalid_counts.remove(&at);
                            }),
                        )),
                )
                .child(more),
        );
        let mut menu = Vec::new();
        match (parsed, catalog) {
            (Loot::Roll { key, .. }, _) if !editing => {
                let blocked = if invalid {
                    Some("Correct the roll count first.")
                } else if !state.tables.idle() {
                    Some("Finish or clear the pending roll first.")
                } else {
                    None
                };
                let table = catalog.and_then(|c| c.table(&key));
                below = catalog.and_then(|_| match table {
                    Some(t) => t.fault(),
                    None => Some(format!("No roll table has the key “{key}”.")),
                });
                let title = table.map_or_else(|| key.clone(), |t| format!("{key} · {}", t.dice));
                row = row.child(
                    div().flex_1().min_w_0().child(
                        kit::Button::quiet(self.id(&format!("table:{at}")), title)
                            .fit()
                            .density(Density::Read)
                            .icon(icons::DICE)
                            .icon_after(icons::DOWN)
                            .name(format!("Table for {row_name}"))
                            .blocked(blocked)
                            .on_click(kit::clicked(cx, self.open_roll(at, false))),
                    ),
                );
                if table.is_some() && below.is_none() {
                    row = row.child(
                        kit::Button::quiet(self.id(&format!("now:{at}")), "Roll now")
                            .density(Density::Read)
                            .name(format!("Roll {key} now for {row_name}"))
                            .blocked(blocked)
                            .on_click(kit::clicked(cx, self.open_roll(at, true))),
                    );
                } else if below.is_some() {
                    row = row.child(kit::status(&kit::Status::new(
                        icons::WARN,
                        "Cannot roll",
                        colors().result.warning,
                    )));
                }
            }
            (Loot::Text(_), Some(catalog))
                if !editing
                    && (catalog.item(&reward).is_some()
                        || loot_editor::single_target(&reward).is_some()) =>
            {
                row = row.child(self.reward(&format!("line:{at}"), &reward, catalog, cx));
                menu.push(
                    kit::MenuItem::new("Edit")
                        .icon(icons::EDIT)
                        .on_click(kit::clicked(
                            cx,
                            self.update(move |state| {
                                state.edits.insert(at, qty);
                                state.focus_edit.set(Some(at));
                            }),
                        )),
                );
            }
            _ => {
                let target = self.clone();
                let blur = self.clone();
                let focus = state.focus_edit.get() == Some(at);
                if focus {
                    state.focus_edit.set(None);
                }
                row = row.child(
                    div().flex_1().min_w_0().child(
                        kit::TextField::new(self.id(&format!("line:{at}")), reward)
                            .name(row_name.clone())
                            .placeholder("What the party finds")
                            .focus_selected(focus)
                            .on_change(kit::on_edit(cx, move |root, words: &str| {
                                target.change(root, |lines, s| {
                                    s.edits.insert(at, qty);
                                    if target.owner.one_cell() && words.contains(SEPARATOR) {
                                        s.reason = Some(loot_editor::NO_SEPARATOR.into());
                                    } else if let Some(line) = lines.get_mut(at) {
                                        *line = loot_editor::Reward::new(words).line(qty);
                                        s.reason = None;
                                    }
                                })
                            }))
                            .on_blur(super::editor::on_key(cx, move |root| {
                                blur.change(root, |lines, s| {
                                    if s.edits.remove(&at).is_some()
                                        && lines.get(at).is_some_and(|l| l.trim().is_empty())
                                    {
                                        lines.remove(at);
                                        s.splice_rows(at, 1, 0);
                                    }
                                });
                            })),
                    ),
                );
            }
        }
        let target = self.clone();
        let remove = kit::clicked(cx, move |root| {
            target.change(root, |lines, state| {
                if at < lines.len() {
                    let before = lines.clone();
                    let removed = lines.remove(at);
                    let removed_count = state.invalid_counts.remove(&at);
                    let removed_edit = state.edits.remove(&at);
                    state.splice_rows(at, 1, 0);
                    state.undo = Some(Undo {
                        at,
                        removed_count,
                        removed_edit,
                        removed: 1,
                        added: 0,
                        before,
                        after: lines.clone(),
                        message: format!("Removed {}.", loot_editor::plain(&removed)),
                        action: "Undo remove loot",
                    });
                }
            });
        });
        let row = if menu.is_empty() {
            row.child(
                kit::IconButton::new(
                    self.id(&format!("remove:{at}")),
                    icons::REMOVE,
                    format!("Remove {row_name}"),
                )
                .on_click(remove),
            )
        } else {
            menu.push(
                kit::MenuItem::new("Remove")
                    .rule_before()
                    .removal()
                    .on_click(remove),
            );
            row.child(super::common::row_menu(
                self.id(&format!("menu:{at}")),
                &row_name,
                menu,
            ))
        };
        kit::v_flex()
            .child(row)
            .children(invalid.then(|| reason(format!("Enter 1–{max}. Esc keeps {count}."))))
            .children(below.map(reason))
    }
}

#[test]
fn a_focused_quantity_in_an_older_draft_supersedes_the_blank_rows_old_count() {
    let mut saved = serde_json::to_value(LootState::default()).unwrap();
    saved["editing"] = serde_json::json!([1, 2]);
    saved["count"] = serde_json::json!([1, "4"]);
    let mut list: LootState = serde_json::from_value(saved).unwrap();
    list.restore_edits(&["Roll gems".into(), String::new()]);
    assert_eq!(list.edits[&1], 4);
}
