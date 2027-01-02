//! The editor of an encounter or a group: its head, its columns and what stands around the rows.

use super::*;
use crate::gui::kit::WithTooltip as _;
use crate::gui::links;
use crate::gui::theme::{
    Density, FORM_WIDTH, HAIRLINE_WIDTH, L, LIST_MEASURE, M, PANEL_MIN_WIDTH, READER_MEASURE,
    SCROLL_BAR_WIDTH, TypeFace, XXL,
};
use crate::state_context::Slot;
use gpui::px;
use splat_encounters_ui::encounters::{
    EditorFocus, Fault, ListAction, Rating, RowLine, Start, Table, Word,
};

pub(super) const NARROW: Pixels = px(760.0);
const COLUMN_MOST: Pixels = px(640.0);
const LOOKUP_MOST: Pixels = px(440.0);
pub(super) const PARTY_OPEN: Slot<bool> = Slot::new("encounter_party_open");

fn beside_lookup(root: &SplatRoot) -> bool {
    root.app.page == crate::Page::Encounters
        && root.app.lookup.place() == crate::lookup::Place::Panel
        && !root.app.lookup.on_trackers()
        && root.app.encounters.editor_open()
}

/// The words that the DM reads aloud have lines of one length beside the roster, at each size.
const NOTES_WIDTH: Pixels = px(600.0);

fn editor_limit(add_width: Pixels) -> Pixels {
    NOTES_WIDTH + LIST_MEASURE + XXL + S + SCROLL_BAR_WIDTH + add_width
}

pub(crate) fn work_limit(root: &SplatRoot) -> Option<Pixels> {
    beside_lookup(root).then(|| editor_limit(PANEL_MIN_WIDTH) + M * 2.0 + PANEL_MIN_WIDTH)
}

pub(crate) fn lookup_width(root: &SplatRoot, room: Pixels) -> Option<Pixels> {
    if root.app.page == crate::Page::Encounters && !root.app.encounters.editor_open() {
        let natural = px(crate::design::side_panel_width(f32::from(room)));
        let beside = room - M * 2.0 - list::LEDGER_COLUMNS;
        let tight = beside >= PANEL_MIN_WIDTH && natural > beside;
        return Some(if tight { PANEL_MIN_WIDTH } else { natural });
    }
    let available = room - M * 2.0 - NARROW;
    (beside_lookup(root) && available >= PANEL_MIN_WIDTH)
        .then(|| add_share(room).min(available).min(LOOKUP_MOST))
}

fn add_share(room: Pixels) -> Pixels {
    (room * 0.30).clamp(PANEL_MIN_WIDTH, READER_MEASURE).round()
}

/// Keeps the width of the page's content for the next frame.
pub(super) fn probe(root: &SplatRoot) -> impl IntoElement + use<> {
    let room = Rc::clone(&root.pages.encounters.room);
    kit::on_prepaint(move |bounds, window, _| {
        if room.replace(Some(bounds.size.width)) != Some(bounds.size.width) {
            window.refresh();
        }
    })
}

/// The room of the editor, and the natural width of its add column.
fn widths(root: &SplatRoot, window: &Window, cx: &gpui::App) -> (Pixels, Pixels) {
    let page = root.page_width(window, cx);
    let content = root.pages.encounters.room.get().unwrap_or(page).min(page);
    let add = if beside_lookup(root) {
        add_share(content)
    } else {
        let window = f32::from(window.viewport_size().width);
        px(crate::design::side_panel_width(window)).min(READER_MEASURE)
    };
    let most = (content - PANEL_MIN_WIDTH).max(PANEL_MIN_WIDTH);
    (content, add.min(most))
}

#[derive(Clone, Copy)]
enum Layout {
    /// One column at a time.
    Tabs(Writing),
    /// The notes under the rows.
    Stacked(Writing),
    /// The notes beside the rows.
    Beside(Writing),
}

#[derive(Clone, Copy)]
struct Writing {
    width: Pixels,
    least: usize,
    most: usize,
}

impl Layout {
    fn writing(self) -> Writing {
        match self {
            Self::Tabs(writing) | Self::Stacked(writing) | Self::Beside(writing) => writing,
        }
    }

    fn new(content: Pixels, add: Pixels, window: &Window) -> Self {
        let lines = (window.viewport_size().height / Type::Prose.line_px()) as usize;
        let most = (lines / 4).max(10);
        let least = 7 + most / 10;
        let under = |width| Writing {
            width,
            // A low window keeps the start of the field in view under a short roster.
            least: lines.saturating_sub(23).clamp(3, least),
            most,
        };
        if content < NARROW {
            return Self::Tabs(under(content));
        }
        let room = content.min(editor_limit(add)) - add - S - SCROLL_BAR_WIDTH;
        let columns = room - XXL;
        if columns < READER_MEASURE + NOTES_WIDTH {
            return Self::Stacked(under(room.min(NOTES_WIDTH)));
        }
        Self::Beside(Writing {
            width: NOTES_WIDTH,
            least,
            most,
        })
    }
}

impl Writing {
    fn columns(self, writing: Div, list: Div) -> Div {
        let writing = writing
            .w(self.width + L)
            .flex_none()
            .border_r(HAIRLINE_WIDTH)
            .border_color(colors().hairline)
            .pr(L - HAIRLINE_WIDTH);
        let list = list.flex_1().min_w_0().max_w(LIST_MEASURE).ml(L);
        kit::flex_row().w_full().child(writing).child(list)
    }

    fn under(self, field: impl IntoElement) -> Div {
        div().max_w(self.width).child(field)
    }

    /// Leave one blank line after the words when the rest of the column fits.
    fn rows_for(
        self,
        key: Uuid,
        words: &str,
        scroll: &gpui::ScrollHandle,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> (usize, gpui::Canvas<()>) {
        let columns = (self.width / (Type::Prose.line_px() / 2.0)) as usize;
        kit::scroll::prose_rows(
            name_id(format!("roster-notes-space:{key}")),
            // Ask for the actual spare rows. The current scroll range includes
            // the note itself, so a tall field could keep the roster scrolling.
            0,
            |spare| {
                // Give up one line when it lets the last control fit without scrolling.
                if spare >= 3 && spare + 1 == self.least {
                    return spare;
                }
                let limit = if spare < self.least {
                    // Even the shortest field needs a scrolling roster. Leave a
                    // third of the view for the controls around the passage.
                    let room = scroll.bounds().size.height * (2.0 / 3.0) - S;
                    self.most.max((room / Type::Prose.line_px()) as usize)
                } else {
                    spare
                };
                let lines = words.split('\n').take(limit);
                let rows: usize = lines
                    .map(|line| 1 + line.chars().count() / columns.max(1))
                    .sum();
                (rows + 1).clamp(self.least, limit)
            },
            (scroll, Pixels::ZERO),
            window,
            cx,
        )
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    which: Roster,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let group = which == Roster::Group;
    let leave = kit::on_act(cx, |root| root.app.encounters.back());
    let editor = kit::pane_step::form(Default::default(), leave).size_full();
    row::follow_mark(root, window, cx);
    root.app.encounters.read_owned_groups();
    let conflict = root.app.encounters.disk_views().into_iter().next();
    let (id, acts) = if group {
        ("group-editor", "group-editor-footer")
    } else {
        ("encounter-editor", "encounter-editor-footer")
    };
    if let Some((note, disk)) = conflict {
        let name = if group {
            "group-disk"
        } else {
            "encounter-disk"
        };
        let (word, label) = root.app.encounters.back_to();
        let back = kit::Button::quiet("disk-back", word)
            .icon(icons::HISTORY_BACK)
            .name(label)
            .on_click(page_act(cx, Encounters::back));
        let body = creature::disk(name, &disk, Some(note), cx);
        let pane = kit::Pane::editor(id, kit::button::flush_toolbar(back), body)
            .messages(results(acts, root, cx));
        return editor.child(pane).into_any_element();
    }
    let busy = kit::field::typing(window)
        || root.modal_open(window, cx)
        || super::super::lookup::has_keyboard(root, window, cx);
    root.app.encounters.place_recovered(busy);
    let fault = root.app.encounters.fault();
    let (content, natural) = widths(root, window, cx);
    let form = root.app.encounters.creature_form().is_some();
    if root.app.encounters.open.focus == Some(EditorFocus::Search) {
        root.pages
            .encounters
            .loot
            .values_mut()
            .for_each(loot::State::close);
    }
    let picker = if form || content < NARROW || group || !root.app.encounters.is_read() {
        None
    } else {
        loot::picker(root, window, cx)
    };
    // Keep the roster. Give up the notes column first, then the separate reader.
    let room = !form && !beside_lookup(root) && content >= NARROW + PANEL_MIN_WIDTH;
    let share = (content * 0.235)
        .round()
        .clamp(PANEL_MIN_WIDTH, COLUMN_MOST);
    let natural = if room { share } else { natural };
    let range = PANEL_MIN_WIDTH..=COLUMN_MOST;
    let add = kit::EdgeColumn::new(kit::edge::ADD, kit::edge::Side::Right, natural, range)
        .page_keeps(PANEL_MIN_WIDTH);
    let add_width = add.width(content, cx);
    let available = content - add_width - (NARROW - PANEL_MIN_WIDTH);
    let block = (room && available >= PANEL_MIN_WIDTH).then_some(share.min(available));
    let remaining = content - block.unwrap_or_default();
    let layout = Layout::new(remaining, add_width, window);
    let target = if group {
        SaveTarget::Group
    } else {
        SaveTarget::Encounter
    };
    let scope = super::super::save::scope(target);
    // Loot, the party and the groups have no stat block. Their list takes its room, so no other
    // column moves.
    let other = picker.is_some() || !root.pages.encounters.finder.creatures();
    let (reader, add) = match block {
        Some(width) if other => (None, add.spans(width)),
        _ => (block, add),
    };
    let head = head(root, which, layout, fault.as_ref(), cx).key_context(scope);
    let body = if root.app.encounters.is_read() {
        body(root, which, (layout, add, reader, picker), window, cx)
    } else {
        kit::reading("Reading this campaign…").into_any_element()
    };
    root.app.encounters.open.take_focus(EditorFocus::Name);
    let page = &root.app.encounters;
    let mut lines = Vec::new();
    if let Some(error) = page.save_error() {
        let words = format!("The {} was not saved. {error}", page.draft_kind());
        lines.push(kit::Message::new(kit::Tone::Error, words).into_any_element());
    }
    // The bar names what stops a changed draft.
    let said = page.encounter_dirty();
    if let Some(fault) = fault.filter(|fault| !said && fault.tone != kit::Tone::Info) {
        let message = kit::Message::new(fault.tone, fault.words.clone());
        let message = row::fault_button(&fault, false, cx)
            .into_iter()
            .fold(message, kit::Message::action);
        lines.push(message.into_any_element());
    }
    let notes = page.file_notes().into_iter();
    lines.extend(notes.map(|(words, tone)| kit::Message::new(tone, words).into_any_element()));
    lines.extend(results(acts, root, cx));
    let probe = probe(root);
    let head = kit::v_flex().child(head).child(kit::rule());
    let body = div().size_full().pt(S).child(body);
    let pane = kit::Pane::editor(id, head, body).messages(lines);
    editor
        .relative()
        .child(probe)
        .child(
            kit::focus::cut_past_ring(div().h_full())
                .max_w(editor_limit(add_width) + block.unwrap_or_default() + XS)
                .child(pane),
        )
        .into_any_element()
}

fn head(
    root: &mut SplatRoot,
    which: Roster,
    layout: Layout,
    fault: Option<&Fault>,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let focus = root.app.encounters.open.focus == Some(EditorFocus::Name);
    let group = which == Roster::Group;
    let plan = (!group).then(|| list::with_story(root, |page, story| page.plan_offer(story)));
    let page = &root.app.encounters;
    let (id, title, target, label) = if group {
        ("group", "Group name", SaveTarget::Group, "Save group")
    } else {
        let target = SaveTarget::Encounter;
        ("encounter", "Encounter name", target, "Save encounter")
    };
    let Some((key, name)) = page.open.title() else {
        return div();
    };
    let (word, back_name) = page.back_to();
    let back = kit::Button::quiet(name_id(format!("{id}-back")), word)
        .icon(icons::HISTORY_BACK)
        .name(back_name)
        .on_click(page_act(cx, |page| page.back()));
    let name = kit::TextField::new(name_id(format!("{id}-name:{key}")), name)
        .name(title)
        .placeholder(title)
        .text_type(Type::Title)
        .focus_selected(focus)
        .on_change(page_edit(cx, |page, words: &str| page.rename(words)))
        .on_enter(kit::on_act(cx, |root| {
            finder::reset(root);
            root.app.encounters.ask_focus_search();
        }));
    let state = page.save_state(fault);
    let untouched = state.changed && !page.open.kept();
    let mut bar = kit::SaveBar::new(id, label, &state)
        .untouched(untouched)
        .local_draft()
        .key(save_target(root) == Some(target))
        .on_save(kit::clicked(cx, move |root| save(root, target)))
        .on_discard(page_act(cx, move |page| page.discard()));
    if untouched {
        bar = bar.on_cancel(page_act(cx, |page| page.back()));
    }
    // A save comes first: the plan links the file. The button keeps its place, so Save does not move.
    // An encounter in a fight has one more button there, and its row keeps the act.
    let retry = page.retrying_fight();
    let start = page.start_button().filter(|_| !group && !retry);
    let in_fight = start
        .as_ref()
        .is_some_and(|start| start.another().is_some());
    let changed = state.changed;
    let plan = plan.flatten().filter(|_| !in_fight);
    let plan = plan.map(|(words, plan)| {
        let plan = plan.filter(|_| !changed);
        let button = kit::Button::quiet("encounter-plan", words)
            .blocked(plan.is_none().then_some("Save the encounter first."));
        match plan {
            Some(plan) => button.on_click(list::act(cx, ListAction::Plan(plan))),
            None => button,
        }
    });
    let review = fault.filter(|_| state.changed);
    let review =
        review.and_then(|fault| row::fault_button(fault, matches!(layout, Layout::Tabs(_)), cx));
    let (bar, reason) = bar.reason_line(review);
    let (help, running) = start
        .as_ref()
        .map(|start| (start.help, start.run_state.clone()))
        .unwrap_or_default();
    let running = running.map(|words| {
        let status = kit::Status::new(icons::RUN, words, colors().muted);
        kit::status(&status)
    });
    // Reserve room for the save state and its button. The fight buttons can wrap together.
    let toolbar = |name: Option<Div>| {
        kit::wrapping_row()
            .gap_x(S)
            .gap_y(XS)
            .child(kit::button::flush_toolbar(back))
            .children(running)
            .children(name)
            .child(div().flex_1().min_w(PANEL_MIN_WIDTH).child(bar))
            .children(plan)
            .children(start.map(|start| start_buttons(&start, changed, cx)))
    };
    let name = div().min_w_0().child(name);
    let head = match layout {
        Layout::Beside(_) => {
            let toolbar = toolbar(Some(name.w(READER_MEASURE)));
            // Split the padding so a result clears the name as well as the rule below.
            let gap = XS / 2.;
            kit::v_flex()
                .gap(gap)
                .pb(S - gap)
                .child(toolbar)
                .child(reason)
        }
        Layout::Stacked(Writing { width, .. }) | Layout::Tabs(Writing { width, .. }) => {
            // The name stays the same width as a reason or a result comes and goes.
            let (width, reason) = if matches!(layout, Layout::Tabs(_)) {
                (width / 2., reason.min_w_0())
            } else {
                (width, reason.min_w(READER_MEASURE + L))
            };
            let title = kit::h_flex()
                .gap(S)
                .child(name.w(width))
                .child(reason.flex_1());
            kit::v_flex()
                .gap(XS)
                .pb(XS)
                .child(toolbar(None))
                .child(title)
        }
    };
    let help = if retry {
        Some("Return to Session to start the fight from its plan line.")
    } else {
        help
    };
    head.children(help.map(kit::help))
}

fn start_buttons(start: &Start, changed: bool, cx: &mut Context<SplatRoot>) -> Div {
    let press = |cx: &mut Context<SplatRoot>, another: bool| {
        press(cx, move |root| {
            let Some(id) = root.app.encounters.open.id() else {
                return;
            };
            crate::gui::pages::sessions::fight::draft(root, id, another, move |root| {
                if let Some(active) = root.app.campaigns.active_campaign() {
                    root.app.encounters.start(another, &active);
                }
            });
        })
    };
    let first = kit::Button::secondary("encounter-start", start.word)
        .icon(icons::RUN)
        .reserve_label(start.reserve)
        .blocked(start.blocked())
        .hint(start.hint)
        .on_click(press(cx, false));
    let another = start.another().map(|blocked| {
        let longest = "Save and start another fight";
        let label = if changed {
            longest
        } else {
            crate::encounters::START_ANOTHER_FIGHT
        };
        kit::Button::quiet("encounter-start-another", label)
            .reserve_label(longest)
            .blocked(blocked)
            .on_click(press(cx, true))
    });
    kit::h_flex()
        .flex_none()
        .gap(S)
        .child(first)
        .children(another)
}

fn body(
    root: &mut SplatRoot,
    which: Roster,
    (layout, add, block, picker): (Layout, kit::EdgeColumn, Option<Pixels>, Option<AnyElement>),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let group = which == Roster::Group;
    let narrow = matches!(layout, Layout::Tabs(_));
    let content = root.pages.encounters.room.get();
    let content = content.unwrap_or_else(|| root.page_width(window, cx));
    let form = root.app.encounters.creature_form().is_some();
    let page = &root.app.encounters;
    let table = page.open.group.as_ref().filter(|_| group);
    let table = table.map_or(Table::Roster, |open| Table::Group(open.id));
    let count: usize = page
        .rows(table)
        .iter()
        .map(|row| row.number() as usize)
        .sum();
    let adding = narrow && page.pane == NarrowPane::Add;
    // Without the search on screen, a late answer would take the keyboard from another control.
    if form || picker.is_some() || narrow && !adding {
        root.app.encounters.open.take_focus(EditorFocus::Search);
    }
    let rows = (!adding).then(|| {
        let column = match table {
            Table::Roster => roster(root, layout, window, cx),
            Table::Group(id) => {
                let column = members(root, id, Some(layout), window, cx);
                (column, None)
            }
        };
        let (id, drop) = if group {
            ("group-members", "group-members-drop")
        } else {
            ("encounter-roster", "encounter-roster-drop")
        };
        let owner = root.pages.encounters.editor.unwrap_or_default();
        let pane = kit::Pane::new((id, owner.as_u128() as u64))
            .scroll(&root.pages.encounters.roster_scroll)
            .child(column.0);
        let pane = match column.1 {
            Some(heading) => pane.header(heading),
            None => pane,
        };
        finder::drop_target(drop, which, pane, cx)
    });
    let side = (adding || !narrow).then(|| match picker {
        _ if form => creature::pane(root, cx),
        Some(picker) => picker,
        None => finder::render(root, which, narrow, block.is_some(), window, cx),
    });
    if !narrow {
        let side = div()
            .size_full()
            .border_l(HAIRLINE_WIDTH)
            .border_color(colors().hairline)
            .pl(M - HAIRLINE_WIDTH)
            .children(side);
        let side = kit::target(div().size_full().child(side), "column encounter_add");
        let reader = block.map(|width| {
            div()
                .h_full()
                .flex_none()
                .w(width)
                .pl(M)
                .border_l(HAIRLINE_WIDTH)
                .border_color(colors().hairline)
                .child(finder::reader(root, which, window, cx))
        });
        return kit::flex_row()
            .size_full()
            .child(div().flex_1().min_w_0().h_full().pr(S).children(rows))
            .child(add.render(content, side, window, cx))
            .children(reader)
            .into_any_element();
    }
    let (id, list, other) = match (group, form) {
        (true, _) => ("group-narrow-tabs", "Members", "Add creatures"),
        (_, true) => ("encounter-narrow-tabs", "Roster", "This creature"),
        _ => ("encounter-narrow-tabs", "Roster", "Add participants"),
    };
    let list = match count {
        0 => list.to_owned(),
        count => format!("{list} {}", crate::design::grouped_number(count)),
    };
    let tabs = kit::Segmented::new(id, [list, other.to_owned()], usize::from(adding)).on_select(
        kit::on_edit(cx, |root: &mut SplatRoot, at: &usize| {
            let pane = if *at == 0 {
                NarrowPane::Roster
            } else {
                NarrowPane::Add
            };
            root.app.encounters.pane = pane;
        }),
    );
    let cost = cost(root).filter(|_| !group);
    let header = kit::h_flex()
        .gap(L)
        .justify_between()
        .child(tabs)
        .children(cost);
    kit::tabs::scope(kit::v_flex(), id)
        .size_full()
        .gap(XS)
        .child(header)
        .child(div().flex_1().min_h_0().children(rows).children(side))
        .into_any_element()
}

/// The XP and the rating of the open encounter.
fn cost(root: &SplatRoot) -> Option<Div> {
    let c = colors();
    let (word, words) = root.app.encounters.difficulty()?.of_roster()?;
    let cost = kit::wrapping_row().items_baseline().gap_x(S);
    let cost = cost.children(word.map(|word| kit::text(Type::NumeralLarge, c.text, word)));
    let cost = cost.child(kit::text(Type::Small, c.muted, words));
    let groups = root.app.encounters.all_groups().next().is_some();
    Some(cost.children(groups.then(|| kit::secondary_text(" · without its groups"))))
}

/// How far the XP is, on the budgets of the three words. The word of now stands in the heading.
fn budget_bar(rating: &Rating) -> impl IntoElement {
    let c = colors();
    let [low, moderate, high] = rating.budgets;
    let parts = [
        (Word::Low, 0, low),
        (Word::Moderate, low, moderate),
        (Word::High, moderate, high),
    ];
    let parts = parts.into_iter().filter(|(_, from, to)| from < to);
    let parts = parts.map(|(word, from, to)| {
        let share = |part: u64, of: u64| gpui::relative(part as f32 / of as f32);
        let full = share(rating.xp.clamp(from, to) - from, to - from);
        let track = div().h(XS).w_full().bg(c.hairline);
        let track = track.child(div().h_full().w(full).bg(c.muted));
        let label = if word == rating.word { "" } else { word.text() };
        kit::v_flex()
            .w(share(to - from, high))
            .min_w_0()
            .pr(HAIRLINE_WIDTH)
            .child(track)
            .child(kit::text(Type::Small, c.muted, label).text_right())
    });
    kit::flex_row()
        .id("difficulty-budgets")
        .w_full()
        .with_tooltip(rating.budget_line())
        .children(parts)
}

/// The others of the roster, by count and cost.
fn composition(root: &SplatRoot, lines: &[RowLine], cost: Option<Div>) -> Div {
    let others = || lines.iter().filter(|line| !line.party);
    let page = &root.app.encounters;
    let enemies = others().all(|line| {
        let side = page.row(&line.key).map(|row| row.side_now(""));
        side.is_none_or(|side| side == "enemies")
    });
    let label = if enemies {
        "Enemies"
    } else {
        "Other participants"
    };
    let count = others().map(|line| line.count as usize).sum();
    let difficulty = page.difficulty();
    let budgets = difficulty
        .as_ref()
        .and_then(|difficulty| difficulty.rating.as_ref().map(budget_bar));
    kit::v_flex()
        .child(heading(label, count, div().children(cost)))
        .children(budgets)
        .child(kit::rule())
}

fn roster(
    root: &mut SplatRoot,
    layout: Layout,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (Div, Option<AnyElement>) {
    let lines = row::lines(root, Table::Roster);
    let party: Vec<_> = lines.iter().filter(|line| line.party).collect();
    let page = &root.app.encounters;
    let wanted = [
        &page.row_added,
        &page.row_focus,
        &root.pages.encounters.reveal,
    ];
    if party
        .iter()
        .any(|line| wanted.contains(&&Some(line.key.clone())))
    {
        root.ctx.set(PARTY_OPEN, true);
    }
    let open = root.ctx.get(PARTY_OPEN).unwrap_or_default();
    let mut column = kit::v_flex().w_full();
    if !party.is_empty() {
        let label = party_label(&party);
        let act = if open { "Collapse" } else { "Expand" };
        let fold = kit::Button::quiet("roster-party", label.clone())
            .fit()
            .icon(kit::fold::caret(open))
            .name(format!("{act} {label}"))
            .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                root.ctx.set(PARTY_OPEN, !open);
            }));
        column = column.child(kit::button::flush_toolbar(fold));
    }
    // The tabs have the cost beside them.
    let cost = cost(root).filter(|_| !matches!(layout, Layout::Tabs(_)));
    let title = composition(root, &lines, cost);
    let title = kit::target(title, "Pinned difficulty").into_any_element();
    let mut heading = None;
    let mut pinned = None;
    match layout {
        Layout::Tabs(_) => heading = Some(title),
        Layout::Stacked(_) => {
            pinned = Some(div().pr(SCROLL_BAR_WIDTH).child(title).into_any_element());
        }
        Layout::Beside(writing) => {
            let notes = section_title("Read-aloud and notes");
            let title = writing
                .columns(div().child(notes), div().child(title))
                .pr(SCROLL_BAR_WIDTH);
            pinned = Some(title.into_any_element());
        }
    }
    let expanded = root.app.encounters.open.expanded.clone();
    let empty = lines.iter().all(|line| line.party);
    let rows = lines.iter().enumerate();
    let heroes = rows.clone().filter(|(_, line)| line.party);
    for (at, line) in heroes.chain(rows.filter(|(_, line)| !line.party)) {
        let quiet = line.gone.is_none()
            && line.fault.is_none()
            && line.changed.is_none()
            && !root.app.encounters.row_unfinished(&line.key);
        if line.party && !open && quiet && expanded.as_ref() != Some(&line.key) {
            continue;
        }
        if !line.party {
            column = column.children(heading.take());
        }
        column = column.child(row::row(root, Table::Roster, line, at, window, cx));
    }
    if empty {
        let words = "Add a creature from the search or choose a saved group.";
        column = column
            .children(heading)
            .child(kit::secondary_text(words).py(S));
    }
    let faults = root.app.encounters.unread_rows(Table::Roster);
    let active = root.app.campaigns.active_campaign();
    let draft = root.app.encounters.open.draft.as_ref();
    let file = active.zip(draft);
    let file = file.map(|(active, draft)| (active.path.clone(), draft.path.clone()));
    column = column.children(unread_rows("roster", &faults, file.as_ref()));
    let Some(draft) = root.app.encounters.open.draft.as_ref() else {
        return (column, pinned);
    };
    let (key, words) = (draft.key, draft.notes.as_str().to_owned());
    let note = (key, draft.id, draft.path.clone(), draft.notes.snapshot());
    let loot_owned = draft.loot_owned();
    let placeholder = "Read this to the table. Then your tactics.";
    let notes = notes(root, note, "Read-aloud and notes", placeholder, window, cx);
    let groups = owned_groups(root, window, cx);
    let loot = if loot_owned {
        let beside =
            !matches!(layout, Layout::Tabs(_)) && root.app.encounters.creature_form().is_none();
        loot::list(root, &key.to_string(), "the encounter", beside, window, cx)
    } else {
        let why =
            "The Loot section of this note has more than a list. Edit it in Read-aloud and notes.";
        kit::v_flex()
            .child(kit::group_heading("Encounter loot", 0, false))
            .child(kit::secondary_text(why))
    };
    let options = options(root, cx);
    let scroll = &root.pages.encounters.roster_scroll;
    let (rows, fit) = layout.writing().rows_for(key, &words, scroll, window, cx);
    let notes = notes.rows(rows);
    let column = match layout {
        Layout::Beside(writing) => {
            let column = column.child(groups).child(loot.pt(L));
            let column = kit::target(column, "Roster column");
            // Measure only the notes and options, even when the roster is taller.
            let form = kit::v_flex()
                .relative()
                .child(notes)
                .child(options)
                .child(fit);
            writing.columns(div().child(form), column)
        }
        Layout::Tabs(writing) | Layout::Stacked(writing) => column
            .relative()
            .child(groups)
            .child(loot.pt(L))
            .child(section_title("Read-aloud and notes"))
            .child(writing.under(notes))
            .child(options)
            .child(fit),
    };
    (column, pinned)
}

fn party_label(party: &[&RowLine]) -> String {
    let mut members = 0;
    let mut allies = 0;
    for row in party {
        let count = row.count as usize;
        members += count;
        if row.level.is_none() {
            allies += count;
        }
    }
    let levels: Option<Vec<_>> = party.iter().filter_map(|line| line.level).collect();
    let mut parts = vec!["Party".to_owned()];
    if allies == 0 || levels.is_none() {
        parts.push(crate::design::count(members, "member", "members"));
    } else if members > allies {
        parts.push(crate::design::count(
            members - allies,
            "character",
            "characters",
        ));
    }
    if let Some(levels) = levels {
        if let (Some(low), Some(high)) = (levels.iter().min(), levels.iter().max()) {
            parts.push(if low == high {
                format!("Level {low}")
            } else {
                format!("Levels {low}–{high}")
            });
        }
        if allies > 0 {
            parts.push(crate::design::count(allies, "ally", "allies"));
        }
    } else {
        parts.push("Level not known".into());
    }
    parts.join(" · ")
}

fn options(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Div {
    let page = &root.app.encounters;
    let mut options = kit::v_flex().child(kit::group_heading("Fight options", 0, false));
    if let Some(sync) = page.combat_sync(&root.app.party) {
        let help = if sync.on {
            "The party starts with the HP and conditions on their sheets. When connected, the fight and D&D Beyond stay matched."
        } else {
            "The party starts from their saved copies and the starting values here. To sync a fight, select Start combat sync during the fight."
        };
        let label = splat_party::combat_sync::COMBAT_SYNC;
        let tick = kit::Checkbox::new("encounter-sync", label, sync.on)
            .hint(help)
            .on_click(page_act(cx, |page| {
                page.edit_encounter(|draft| draft.more.combat_sync ^= true)
            }));
        let connect = sync.connect.then(|| {
            kit::Link::new("encounter-connect", "Open Settings")
                .small()
                .on_click(app_act(cx, |app| app.open_sign_in()))
        });
        let line = sync.line.map(|line| {
            let words = kit::text(Type::Small, colors().text, line);
            let words = words.min_w_0().flex_1();
            kit::flex_row()
                .items_baseline()
                .gap(S)
                .child(words)
                .children(connect)
        });
        options = options.child(tick).children(line);
    }
    let draft = page.open.draft.as_ref();
    let keep = draft.is_some_and(|draft| draft.more.repeatable);
    let keep = kit::Checkbox::new("encounter-repeatable", "Keep in Ready when played", keep)
        .hint("Keep this encounter ready for another fight. History keeps each fight.")
        .on_click(page_act(cx, |page| {
            page.edit_encounter(|draft| draft.more.repeatable ^= true)
        }));
    options.child(keep)
}

/// The notes of an open draft: its key, its id, its path and its words.
fn notes(
    root: &mut SplatRoot,
    (key, id, path, snapshot): (
        Uuid,
        Uuid,
        String,
        splat_content_ui::note_editor::history::Snapshot,
    ),
    label: &'static str,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> kit::NoteEditor {
    let file = crate::lookup::NoteFile::new(id, &path);
    let links = links::note_links(root, cx, links::Host::Encounter(id));
    let handles = &mut root.pages.encounters.notes;
    let handle = handles
        .entry(key)
        .or_insert_with(|| kit::NoteHandle::new(placeholder, window, cx));
    let (on_edit, on_step) = (cx.weak_entity(), cx.weak_entity());
    kit::NoteEditor::new(name_id(format!("encounter-notes:{key}")), snapshot, links)
        .handle(handle)
        .name(label)
        .document(file.clone())
        .file(std::path::Path::new(&path))
        .on_note_link(super::super::sessions::note::follow_link(Some(file), cx))
        .on_edit(move |edit, base, _, cx| {
            let answer = on_edit.update(cx, |root, cx| {
                cx.notify();
                root.app.encounters.edit_notes(key, |body| {
                    Some(kit::EditAnswer {
                        applied: Some(body.edit(base, edit)),
                        now: body.snapshot(),
                    })
                })
            });
            answer.ok().flatten()
        })
        .on_step(move |back, _, cx| {
            let answer = on_step.update(cx, |root, cx| {
                cx.notify();
                root.app
                    .encounters
                    .edit_notes(key, |body| body.step(back).then(|| body.snapshot()))
            });
            answer.ok().flatten()
        })
}

/// The encounters of the campaign, for a picker. `unsaved`: also the drafts without a file, which
/// a group cannot belong to.
pub(super) struct GroupOwners {
    pub unsaved: bool,
}

impl kit::PickerSource<SplatRoot> for GroupOwners {
    type Key = Uuid;
    type Matches = splat_encounters_ui::encounters::OwnerChoices;
    type Revision = splat_encounters_ui::encounters::OwnerRevision;

    fn revision(&self, root: &SplatRoot) -> Self::Revision {
        root.app.encounters.owner_revision(self.unsaved)
    }

    fn starting(&self, _: &SplatRoot, found: &Self::Matches, words: &str) -> Option<usize> {
        found.starting(words)
    }

    fn find(&self, root: &SplatRoot, words: &str) -> Self::Matches {
        root.app.encounters.owner_choices(words, self.unsaved)
    }

    fn count(&self, found: &Self::Matches) -> usize {
        found.len()
    }

    fn rows(
        &self,
        root: &SplatRoot,
        found: &Self::Matches,
        range: std::ops::Range<usize>,
    ) -> Vec<kit::PickerRow<Uuid>> {
        let row = |(id, label): (Uuid, String)| {
            use kit::picker::Detail;
            let page = &root.app.encounters;
            let facts = page.draft_summary(id).map(SharedString::from);
            let name = page
                .encounter_name(id)
                .map(splat_encounters_ui::encounters::shown_name);
            let end = name
                .and_then(|name| label.strip_prefix(name)?.strip_prefix(' '))
                .filter(|end| *end != "· Not saved yet");
            let (words, detail) = match (name, end) {
                (Some(name), Some(end)) => {
                    (name, Some(Detail::Suffix(end.to_owned().into(), facts)))
                }
                _ => (label.as_str(), facts.map(Detail::Words)),
            };
            kit::PickerRow {
                key: id,
                words: words.to_owned().into(),
                detail,
            }
        };
        range
            .filter_map(|at| found.get(&root.app.encounters, at))
            .map(row)
            .collect()
    }

    fn position(&self, _: &SplatRoot, found: &Self::Matches, key: &Uuid) -> Option<usize> {
        found.position(*key)
    }
}

fn owner_picker(group: Uuid) -> ElementId {
    name_id(format!("group-belongs:{group}"))
}

fn owned_groups(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) -> Div {
    let focus = root.app.encounters.focus_group.take();
    let Some(draft) = &root.app.encounters.open.draft else {
        return div();
    };
    let (own, target) = (draft.id, draft.add_to);
    let groups = draft.cards().map(|(group, label)| {
        (
            group.owner() != Some(own),
            group.id,
            group.name.clone(),
            group.rows.is_empty() && group.unread().is_empty(),
            label,
        )
    });
    let mut groups: Vec<_> = groups.collect();
    groups.sort_by_key(|(moving, ..)| *moving);
    let moving = groups.iter().filter(|(moving, ..)| *moving).count();
    let staying = groups.len() - moving;
    let title = kit::group_heading("Groups for this encounter", staying, false);
    let mut block = kit::v_flex().child(title);
    for (at, (_, id, name, empty, label)) in groups.into_iter().enumerate() {
        if at == staying {
            block = block.child(kit::group_heading("Moving on save", moving, false));
        }
        let adding = target == Some(id);
        let to_any = page_act(cx, move |page| page.set_owner(id, None));
        let delete = page_act(cx, move |page| page.delete_owned(id));
        let items = vec![
            kit::MenuItem::new("Move to another encounter…")
                .on_click(move |_, window, cx| kit::picker::open(owner_picker(id), window, cx)),
            kit::MenuItem::new("Make available to any encounter").on_click(to_any),
            kit::MenuItem::new("Delete group")
                .rule_before()
                .removal()
                .on_click(delete),
        ];
        let field = kit::TextField::new(name_id(format!("owned-group-name:{id}")), name)
            .name(format!("Group name: {label}"))
            .text_type(Type::Heading)
            .focus_selected(focus == Some(id))
            .on_change(kit::on_edit(
                cx,
                move |root: &mut SplatRoot, words: &str| {
                    let page = &mut root.app.encounters;
                    page.edit_group(id, |group| words.clone_into(&mut group.name));
                },
            ))
            .on_enter(kit::on_act(cx, move |root: &mut SplatRoot| {
                finder::reset(root);
                root.app.encounters.choose_destination(Some(id));
            }));
        let add = kit::Button::quiet(name_id(format!("owned-group-add:{id}")), "Add here")
            .icon(if adding { icons::OK } else { icons::ADD })
            .density(Density::Read)
            .selected(adding)
            .name(format!("Add creatures to {label}"))
            .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                finder::reset(root);
                root.app.encounters.add_here(id);
            }));
        let top = kit::h_flex()
            .gap(S)
            .child(div().flex_1().min_w_0().max_w(FORM_WIDTH).child(field))
            .child(add)
            .child(row_menu(
                name_id(format!("owned-group-menu:{id}")),
                &label,
                items,
            ));
        let reveal = (focus == Some(id)).then(|| kit::reveal::reveal(Align::Top));
        let card = row::card(adding, empty)
            .child(top)
            .child(members(root, id, None, window, cx))
            .children(reveal);
        block = block.child(card).child(kit::gap(S));
    }
    let new = kit::Button::secondary("owned-group-new", "New group for this encounter")
        .icon(icons::ADD)
        .density(Density::Read)
        .hint("Save the group with this encounter. Add it during the fight.")
        .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
            finder::reset(root);
            root.app.encounters.start_owned_group(None);
        }));
    block.child(div().flex().child(new))
}

/// A group's side, owner, members and notes. `layout`: it has the editor for itself.
fn members(
    root: &mut SplatRoot,
    id: Uuid,
    layout: Option<Layout>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let (table, alone) = (Table::Group(id), layout.is_some());
    let page = &root.app.encounters;
    let Some(group) = page.group(id) else {
        return div();
    };
    let (key, side, owner) = (group.key, group.more.side.clone(), group.owner());
    let words = group.notes.as_str().to_owned();
    let path = group.path.clone();
    let note = (key, id, path.clone(), group.notes.snapshot());
    let unread = group.unread();
    let unread: u64 = unread.iter().map(|row| row.count.unwrap_or(1)).sum();
    let (ids, owner_key) = (format!("group-side:{id}"), key.to_string());
    let (choice, _) = row::side_choice(
        root,
        (ids.clone(), &owner_key, "side", "Default side"),
        &side,
        |page, key, side| page.set_default_side(key, side),
        cx,
    );
    let mut column = kit::v_flex()
        .gap(XS)
        .w_full()
        .child(row::labelled("Default side", choice))
        .children(row::hostility(root, ids, table, &side, cx));
    if alone || owner != page.open_encounter() || kit::menu::is_open(&owner_picker(id), window, cx)
    {
        const ANY: &str = "Any encounter";
        let page = &root.app.encounters;
        let name = owner.map(|owner| page.encounter_label(owner));
        let gone = name == Some(None);
        let shown = match name {
            None => ANY.to_owned(),
            Some(name) => name.unwrap_or_else(|| "Deleted encounter".into()),
        };
        let picker = kit::Picker::new(
            owner_picker(id),
            "Belongs to",
            GroupOwners { unsaved: false },
            cx,
        )
        .chosen(shown, owner)
        .choices_width(FORM_WIDTH)
        .search_name("Find an encounter")
        .clear(ANY)
        .density(Density::Read)
        .on_pick(move |root: &mut SplatRoot, pick, _, cx| {
            let to = match pick {
                kit::Pick::Row(id) => Some(id),
                kit::Pick::Clear | kit::Pick::Create(_) => None,
            };
            root.app.encounters.set_owner(id, to);
            cx.notify();
            kit::Answer::Took
        });
        let picker = div().flex_1().child(picker);
        column = column.child(row::labelled("Belongs to", picker));
        column = column.child(match (gone, owner) {
            (true, _) => {
                let words = "Its encounter was deleted, so no fight offers this group. Choose another encounter, or Any encounter.";
                let message = kit::Message::new(kit::Tone::Warning, words);
                message.small().into_any_element()
            }
            (_, None) => kit::help("A run of any encounter offers this group.").into_any_element(),
            _ => kit::help("Only runs of the selected encounter offer this group.")
                .into_any_element(),
        });
    }
    let lines = row::lines(root, table);
    let read: u64 = lines.iter().map(|line| line.count).sum();
    let count = (read + unread) as usize;
    let cost = root.app.encounters.members_heading(id);
    let title = if alone {
        let cost = kit::text(Type::NumeralLarge, colors().text, cost);
        kit::v_flex().pt(S).child(heading("Members", count, cost))
    } else {
        kit::h_flex()
            .gap(S)
            .child(kit::text::group_label("Members", count))
            .child(kit::secondary_text(cost))
    };
    let faults = root.app.encounters.unread_rows(table);
    let empty = lines.is_empty() && faults.is_empty();
    let hint = || kit::secondary_text("Add a creature from the search.");
    // Empty cards can share the Members line with the instruction, even in a stack of groups.
    let title = if empty && !alone {
        kit::wrapping_row()
            .gap_x(S)
            .child(title)
            .child(kit::secondary_text("Add from search."))
    } else {
        title
    };
    column = column
        .child(title)
        .children((!empty || alone).then(kit::rule))
        .children((empty && alone).then(hint));
    let active = root.app.campaigns.active_campaign();
    let file = active.map(|active| (active.path.clone(), path));
    column = column.children(unread_rows(&id.to_string(), &faults, file.as_ref()));
    for (at, line) in lines.iter().enumerate() {
        column = column.child(row::row(root, table, line, at, window, cx));
    }
    let placeholder = "When they arrive and what they want.";
    let editor = notes(root, note, "Group notes", placeholder, window, cx);
    let Some(layout) = layout else {
        let title = if words.is_empty() {
            "Add notes"
        } else {
            "Notes"
        };
        let section = kit::QuietSection::new(name_id(format!("owned-notes:{id}")), title);
        return column.child(section.open(!words.is_empty()).child(editor.rows(4)));
    };
    let scroll = &root.pages.encounters.roster_scroll;
    let (rows, fit) = layout.writing().rows_for(key, &words, scroll, window, cx);
    let editor = editor.rows(rows);
    match layout {
        Layout::Beside(writing) => {
            let notes = kit::v_flex()
                .relative()
                .child(section_title("Group notes"))
                .child(editor)
                .child(fit);
            writing.columns(div().child(notes), kit::target(column, "Roster column"))
        }
        Layout::Tabs(writing) | Layout::Stacked(writing) => column
            .relative()
            .child(section_title("Group notes").mt(S))
            .child(writing.under(editor))
            .child(fit),
    }
}
