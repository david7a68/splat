//! The party inventory, beside the sheet or in its place. A quantity stays local until the DM
//! confirms it.
use super::{Button, SplatRoot, icons, kit};
use crate::gui::kit::list::TreeRow;
use crate::gui::theme::{Density, LIST_MEASURE, MIN_TARGET, S, Type, XS, colors};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div, prelude::*, px,
};
use kit::{RowCommand, RowIds};
use splat_party::inventory::{Bag, Change, Inventory, Item, Review};

pub(super) const WARNING: &str =
    "This changes the party inventory on D&D Beyond. You cannot undo it in Splat.";

#[derive(Default, PartialEq)]
enum View {
    #[default]
    Closed,
    Hidden,
    BesideSheet,
    Selected,
}

#[derive(Default)]
pub(crate) struct State {
    view: View,
    pub(super) keys: kit::KeyList,
    catalog: kit::KeyList,
    pub(super) stacks: kit::KeptIndex,
    pub(super) list: Option<gpui::ListState>,
    hovered: Option<u64>,
    /// The search field takes the keyboard on the next frame.
    pub(super) focus: bool,
}

impl State {
    pub(super) fn visible(&self) -> bool {
        matches!(self.view, View::Selected | View::BesideSheet)
    }
}

/// A closed inventory keeps no place. Another campaign or account closes it too.
pub(super) fn poll(root: &mut SplatRoot) {
    let state = &mut root.pages.party.inventory;
    if !root.app.party.reader.inventory.open {
        if state.view != View::Closed {
            *state = State::default();
        }
    } else if root.app.page != crate::Page::Party {
        state.view = View::Hidden;
        state.hovered = None;
        state.focus = false;
    }
}

/// A sheet or a form can take the inventory's room. Coming back gives its list the keyboard.
pub(super) fn show(
    root: &mut SplatRoot,
    beside: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let covered = root.pages.party.reviewing || root.app.party.by_hand.form.is_some();
    let inv = &root.app.party.reader.inventory;
    let view = if !inv.open {
        View::Closed
    } else if covered || (root.app.party_sheet_open && !beside) {
        View::Hidden
    } else if root.app.party_sheet_open {
        View::BesideSheet
    } else {
        View::Selected
    };
    let returned = view == View::Selected && root.pages.party.inventory.view != View::Selected;
    root.pages.party.inventory.view = view;
    let count = root.app.party.reader.inventory.visible();
    if returned && key_list(root).active(count).is_some() {
        key_list(root).focus(window, cx);
    }
}

pub(super) fn open(root: &mut SplatRoot) {
    root.app.open_party_inventory();
}

pub(super) fn close(root: &mut SplatRoot) {
    root.app.party.reader.inventory.close();
}

/// The list on screen: the catalogue or the stock.
fn key_list(root: &mut SplatRoot) -> &mut kit::KeyList {
    let state = &mut root.pages.party.inventory;
    if root.app.party.reader.inventory.adding() {
        &mut state.catalog
    } else {
        &mut state.keys
    }
}

fn leave_catalog(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.app.party.reader.inventory.leave_catalog();
    root.app.party_sheet_open = false;
    root.pages.party.inventory.focus = false;
    key_list(root).focus(window, cx);
    cx.notify();
}

/// End the open question or count.
fn cancel(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.app.party.reader.inventory.cancel();
    key_list(root).focus(window, cx);
    cx.notify();
}

fn send(root: &mut SplatRoot, shown: &Change, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let session = root.app.settings.campaign_session().1;
    let reader = &mut root.app.party.reader;
    if session.is_some_and(|session| reader.send_inventory(shown, session, &root.ctx)) {
        key_list(root).focus(window, cx);
        cx.notify();
    }
}

pub(crate) fn escape(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let inv = &root.app.party.reader.inventory;
    if !inv.open || !root.pages.party.inventory.visible() {
        return false;
    }
    if inv.adjustment().is_some() {
        cancel(root, window, cx);
    } else if inv.adding() {
        leave_catalog(root, window, cx);
    } else {
        close(root);
        root.pages.party.members.focus(window, cx);
        cx.notify();
    }
    true
}

pub(super) fn footer(root: &SplatRoot, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    let inv = &root.app.party.reader.inventory;
    let error = inv
        .error
        .as_ref()
        .filter(|_| root.pages.party.inventory.visible());
    let error = error.map(|error| kit::Message::new(kit::Tone::Error, error.clone()));
    let result = inv.result.as_ref().map(|result| {
        let (tone, words) = match result {
            Ok(words) => (kit::Tone::Success, words),
            Err(words) => (kit::Tone::Warning, words),
        };
        let dismiss = "Dismiss inventory result";
        let dismiss = kit::IconButton::new("inventory-dismiss", icons::CLOSE, dismiss).on_click(
            kit::clicked(cx, |root| root.app.party.reader.inventory.result = None),
        );
        kit::Message::new(tone, words.clone()).dismiss(dismiss)
    });
    error
        .into_iter()
        .chain(result)
        .map(IntoElement::into_any_element)
        .collect()
}

fn add_item(root: &mut SplatRoot, bag: Option<Bag>) {
    if let Some(session) = root.app.settings.campaign_session().1
        && root.app.party.reader.open_catalog(session, &root.ctx, bag)
    {
        let state = &mut root.pages.party.inventory;
        state.catalog = Default::default();
        state.hovered = None;
        state.focus = true;
    }
}

/// A definition's place in the catalogue is its id: the filter moves its row.
struct Definitions(splat_content::matching::Shown);

impl RowIds for Definitions {
    fn id(&self, row: usize) -> Option<SharedString> {
        Some(self.0.at(row)?.to_string().into())
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        self.0.row_of(id.parse().ok()?)
    }
}

pub(super) fn pane(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let inv = &root.app.party.reader.inventory;
    let blocked = root.app.party.reader.inventory_blocked();
    let (adding, count) = (inv.adding(), inv.visible());
    let filtered = !inv.query().trim().is_empty();
    let wide = width >= px(500.0);
    let title = if adding {
        "Add item"
    } else {
        "Party inventory"
    };
    let state = &mut root.pages.party.inventory;
    let page = match &state.list {
        Some(list) if !adding => {
            ((list.viewport_bounds().size.height / MIN_TARGET).floor() as usize).max(1)
        }
        _ => state.catalog.page(Density::Read.row(), 8),
    };
    let mut keys = kit::Keys::new(count, page, key_list, |root, at, _, cx| {
        choose(root, at, cx)
    });
    let mut lines = count;
    if let Some(shown) = inv.catalog_matches() {
        let definitions = std::rc::Rc::new(Definitions(shown.clone()));
        keys = keys.indexed(move |_| definitions.clone());
    } else if !adding {
        let (shown, items) = inv.stacks();
        let (index, changed) = state.stacks.of_changed(shown, |shown| {
            let id = |place: &Option<usize>| Some(items[(*place)?].id.to_string().into());
            shown.iter().map(id).collect()
        });
        let columns = width >= px(760.0) && !filtered;
        let in_column = |i: usize| shown[i].is_some_and(|at| items[at].contents.is_none());
        lines = state
            .keys
            .two_columns(count, changed, columns, 12, in_column);
        if inv.containers() > 0 && !filtered {
            keys = keys.tree(stock_node, |root, at, open| {
                let inv = &mut root.app.party.reader.inventory;
                let id = inv.stack(at).map(|item| item.id);
                if let Some(id) = id.filter(|id| inv.collapsed(*id) == open) {
                    inv.toggle(id);
                }
            });
        }
        let rows = index.clone();
        keys = keys.rows_with_controls(
            move |_| index.clone(),
            move |root, id| {
                rows.row_of(id)
                    .map_or_else(Vec::new, |at| commands(root, at))
            },
        );
    }
    let mut pane = kit::v_flex()
        .size_full()
        .max_w(LIST_MEASURE)
        .gap(S)
        .child(header(root, &keys, title, wide, blocked, cx));
    let inv = &root.app.party.reader.inventory;
    if let Some(bag) = inv.catalog_bag() {
        let words = format!("Adding to {}", bag.name);
        pane = pane.child(kit::text::one_line(Type::Small, colors().muted, words));
    }
    if let Some(status) = blocked.filter(|_| inv.error.is_none()) {
        pane = pane.child(kit::secondary_text(status));
    }
    let waits = inv.progress().or(blocked);
    if let Some(review) = inv.question() {
        let dialog = question(review, &inv.bags(), waits, window, cx);
        pane = pane.child(dialog.present(window, cx));
    }
    if count == 0 {
        if inv.progress().is_none() && inv.error.is_none() {
            pane = pane.child(kit::help(if !inv.query().is_empty() {
                crate::design::no_matches("items")
            } else if adding {
                "D&D Beyond has no items available to add.".to_owned()
            } else {
                "The party inventory is empty.".to_owned()
            }));
        }
    } else {
        pane = pane.child(rows(root, keys, title, (adding, wide, lines), window, cx));
    }
    // The question stays in view when a filter, a closed bag or a scroll hides its row.
    let inv = &root.app.party.reader.inventory;
    let count = inv
        .adjustment()
        .map(|(item, left)| confirm_count(item, left, inv, waits, cx));
    pane.children(count).into_any_element()
}

/// Add item or the way back, the title where it has room, and the search.
fn header(
    root: &mut SplatRoot,
    keys: &kit::Keys<SplatRoot>,
    title: &'static str,
    wide: bool,
    blocked: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let inv = &root.app.party.reader.inventory;
    let adding = inv.adding();
    let action = if adding {
        Button::quiet("inventory-back", "Inventory")
            .name("Back to inventory")
            .icon(icons::HISTORY_BACK)
            .on_click(cx.listener(|root, _, window, cx| leave_catalog(root, window, cx)))
    } else {
        let count = inv
            .adjustment()
            .map(|_| "Confirm or cancel the count first.");
        Button::secondary("inventory-add", "Add item")
            .opens_form()
            .icon(icons::ADD)
            .blocked(count.or(blocked))
            .on_click(kit::clicked(cx, |root| add_item(root, None)))
    };
    let searches = adding || inv.count().is_some_and(|n| n > 8) || !inv.query().is_empty();
    let search = searches.then(|| {
        let (id, label) = if adding {
            ("inventory-find", "Search D&D Beyond items")
        } else {
            ("inventory-filter", "Filter party inventory")
        };
        let words = inv.query().to_owned();
        let field =
            kit::TextField::search_for(id, words, label, "Find items…", cx, |root, words| {
                root.app.party.reader.inventory.filter(words);
                root.pages.party.inventory.hovered = None;
                if !root.app.party.reader.inventory.adding() {
                    root.pages.party.inventory.list = None;
                }
                key_list(root).reset();
            })
            .clearable("party-inventory-clear", "Clear item search")
            .focus_selected(std::mem::take(&mut root.pages.party.inventory.focus));
        div().flex_1().min_w_0().child(keys.field(field, cx))
    });
    let titled = wide || search.is_none();
    let heading = kit::h_flex()
        .gap(S)
        .w(px(180.0))
        .flex_none()
        .children(wide.then(|| kit::icon(icons::LOOT, Type::Heading, colors().muted)))
        .child(
            kit::v_flex()
                .child(kit::text(Type::Title, colors().text, title))
                .children(wide.then(|| kit::secondary_text("D&D Beyond"))),
        );
    kit::wrapping_row()
        .gap(S)
        .child(kit::button::flush_line([action]).w(px(120.0)).flex_none())
        .children(titled.then_some(heading))
        .children(search)
}

fn rows(
    root: &mut SplatRoot,
    keys: kit::Keys<SplatRoot>,
    title: &'static str,
    (adding, wide, lines): (bool, bool, usize),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let row_keys = keys.clone();
    let rows = div().flex_1().min_h_0();
    if adding {
        let draw = cx.processor(move |root, range: std::ops::Range<usize>, _, cx| {
            let row = |at| catalog_row(root, &row_keys, at, wide, cx);
            range.filter_map(row).collect::<Vec<_>>()
        });
        return rows.child(keys.fill("inventory-catalog", title, root, draw, cx));
    }
    let new = || gpui::ListState::new(lines, gpui::ListAlignment::Top, px(400.0));
    let list = root
        .pages
        .party
        .inventory
        .list
        .get_or_insert_with(new)
        .clone();
    let old = list.item_count();
    if old != lines {
        let start = old.min(lines);
        list.splice(start..old, lines - start);
    }
    let digit = kit::measure::digit_width(window, Type::Body);
    let draw =
        cx.processor(move |root, at, window, cx| stock_row(root, &row_keys, at, digit, window, cx));
    let list = keys.measured("inventory-rows", title, root, &list, draw, cx);
    let inv = &root.app.party.reader.inventory;
    // The count's question follows a short list. Only the edited row can grow, for its reason.
    let extra = inv
        .rejected_count()
        .map_or(Pixels::ZERO, |_| Density::Read.row());
    let height = kit::KeyList::height_for_rows(MIN_TARGET, lines) + extra;
    rows.when(inv.adjustment().is_some(), |rows| rows.max_h(height))
        .child(list)
}

/// What a stack offers from its row's menu and keys.
fn commands(root: &mut SplatRoot, at: usize) -> Vec<RowCommand<SplatRoot>> {
    let inv = &root.app.party.reader.inventory;
    let Some(item) = inv.stack(at).cloned() else {
        return Vec::new();
    };
    let id = item.id;
    let mut commands = Vec::new();
    commands.extend(disclosure(&item, inv).map(|label| {
        RowCommand::menu(label, move |root: &mut SplatRoot, _, cx| {
            root.app.party.reader.inventory.toggle(id);
            cx.notify();
        })
    }));
    if root.app.party.reader.inventory_blocked().is_some() || inv.adjustment().is_some() {
        return commands;
    }
    commands.extend(item.bag().map(|bag| {
        let label = format!("Add item to {}…", bag.name);
        RowCommand::menu(label, move |root, _, cx| {
            add_item(root, Some(bag.clone()));
            cx.notify();
        })
    }));
    if item.blocked.is_none() {
        let ask = move |root: &mut SplatRoot, _: &mut Window, cx: &mut Context<SplatRoot>| {
            root.app
                .party
                .reader
                .inventory
                .confirm(Change::remove(item.clone()));
            cx.notify();
        };
        let remove = RowCommand::keyed(kit::RowAction::Delete, "Remove…", ask);
        commands.push(remove.destructive());
    }
    commands
}

/// Enter or a press asks about a catalogue item, or says why a stack is held.
fn choose(root: &mut SplatRoot, at: usize, cx: &mut Context<SplatRoot>) {
    let reader = &mut root.app.party.reader;
    let free = reader.inventory_blocked().is_none();
    let inv = &mut reader.inventory;
    let change = if let Some(definition) = inv.definition(at).filter(|_| free) {
        Some(Change::Add(
            definition.clone(),
            1,
            inv.catalog_bag().cloned(),
        ))
    } else {
        let held = inv
            .stack(at)
            .filter(|item| !inv.adding() && item.blocked.is_some());
        held.cloned().map(Change::remove)
    };
    if let Some(change) = change {
        inv.confirm(change);
    }
    cx.notify();
}

fn stock_node(root: &SplatRoot, at: usize) -> Option<kit::key_list::TreeNode> {
    let inv = &root.app.party.reader.inventory;
    let item = inv.stack(at)?;
    let parent = item.location.as_ref().map(|bag| bag.id.to_string());
    Some(kit::key_list::TreeNode {
        parent: parent.and_then(|id| root.pages.party.inventory.stacks.row_of(&id)),
        open: container_open(item, inv),
    })
}

fn container_open(item: &Item, inv: &Inventory) -> Option<bool> {
    let folds = inv.query().trim().is_empty() && item.contents.unwrap_or_default() > 0;
    folds.then(|| !inv.collapsed(item.id))
}

fn disclosure(item: &Item, inv: &Inventory) -> Option<String> {
    let verb = ["Expand", "Collapse"][usize::from(container_open(item, inv)?)];
    Some(format!("{verb} {}", item.name))
}

fn stack_count(n: usize) -> String {
    match n {
        0 => "Empty".into(),
        _ => crate::design::count(n, "stack", "stacks"),
    }
}

fn named(part: &str, id: impl std::fmt::Display) -> ElementId {
    ElementId::Name(format!("inventory-{part}-{id}").into())
}

fn catalog_row(
    root: &SplatRoot,
    keys: &kit::Keys<SplatRoot>,
    at: usize,
    wide: bool,
    cx: &Context<SplatRoot>,
) -> Option<AnyElement> {
    let inv = &root.app.party.reader.inventory;
    let d = inv.definition(at)?;
    let held = inv.held(d);
    let loose_only = d.loose_only() && inv.catalog_bag().is_some();
    let hint = match d {
        _ if loose_only => "Loose items only",
        d if d.container => "Container",
        d if d.pack => "Pack",
        d => &d.detail,
    };
    let holding = match held {
        0 => String::new(),
        _ => crate::design::count(held as usize, "copy", "copies"),
    };
    let action = if loose_only { "Choose…" } else { "Add…" };
    let id = named("row", format!("definition-{}-{}", d.kind, d.id));
    let active = root.pages.party.inventory.catalog.active(inv.visible()) == Some(at);
    let c = colors();
    let row = kit::Row::new(id, format!("{} · {hint} {holding} · {action}", d.name))
        .bind(keys, at, cx.weak_entity())
        .selected(active)
        .height(Density::Read.row())
        .child(
            kit::text::one_line(Type::Body, c.text, d.name.clone())
                .flex_1()
                .min_w_0(),
        )
        .when(wide || held == 0 || loose_only, |line| {
            let width = if wide { px(168.0) } else { px(104.0) };
            line.child(kit::text::one_line(Type::Small, c.muted, hint.to_owned()).w(width))
        })
        .child(
            kit::h_flex()
                .justify_end()
                .w(px(80.0))
                .flex_none()
                .child(kit::secondary_text(holding)),
        )
        .child(kit::text(Type::Small, c.accent, action).flex_none());
    Some(row.into_any_element())
}

fn stock_row(
    root: &mut SplatRoot,
    keys: &kit::Keys<SplatRoot>,
    at: usize,
    digit: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let active = keys.active(root) == Some(at);
    let inv = &root.app.party.reader.inventory;
    let Some(item) = inv.stack(at).cloned() else {
        return kit::h_flex()
            .h(MIN_TARGET)
            .px(S + TreeRow::Fold(None).inset(0))
            .gap(S)
            .child(kit::text(Type::Name, colors().text, "Loose items"))
            .child(div().flex_1().child(kit::rule()))
            .into_any_element();
    };
    let id = item.id;
    let hovered = root.pages.party.inventory.hovered;
    let revealed =
        hovered == Some(id) || (active && (window.last_input_was_keyboard() || hovered.is_none()));
    let free = root.app.party.reader.inventory_blocked().is_none();
    let action = item.blocked.as_ref().map_or("", |_| " · Details");
    let row = |words: String| {
        kit::Row::new(named("row", id), format!("{words}{action}"))
            .bind(keys, at, cx.weak_entity())
            .selected(active)
    };
    let line = if let Some(stacks) = item.contents {
        let add = revealed && free && inv.adjustment().is_none();
        bag_line(&item, stacks, inv, add, row, cx).into_any_element()
    } else {
        let staged = inv.adjustment().filter(|(stack, _)| stack.id == id);
        let staged = staged.map(|(_, left)| left);
        let steps = free && (staged.is_some() || (inv.browsing_items() && revealed));
        let well = |count: u32| {
            let digits = kit::stepper::digits(count.into()).max(3);
            kit::stepper::well_for_digit_width(digit, digits)
        };
        let well = well(staged.unwrap_or(item.quantity));
        let count = if steps && item.can_adjust() {
            stepper(&item, staged, inv, well, keys, at, cx).into_any_element()
        } else {
            let count = kit::text(Type::Strong, colors().text, item.quantity.to_string());
            kit::stepper::resting(well, item.can_adjust(), count).into_any_element()
        };
        // The warning of a wrong count grows its row.
        let grows = staged.is_some() && inv.rejected_count().is_some();
        // The counts of a short group align with the first column of a long one.
        let short = root.pages.party.inventory.keys.full_line_in_columns(at);
        stack_line(&item, inv, row)
            .when(staged.is_some(), |line| line.selected(true))
            .when(grows, |line| line.grows())
            .child(count)
            .when(short, |line| {
                line.child(div().w(gpui::relative(0.5)).flex_none())
            })
            .into_any_element()
    };
    kit::v_flex()
        .id(named("area", id))
        .on_hover(kit::on_edit(cx, move |root, over: &bool| {
            let hovered = &mut root.pages.party.inventory.hovered;
            if *over || *hovered == Some(id) {
                *hovered = over.then_some(id);
            }
        }))
        .when(item.contents.is_some() && at > 0, |group| group.pt(XS))
        .child(line)
        .into_any_element()
}

/// A container heads its stacks.
fn bag_line(
    item: &Item,
    stacks: usize,
    inv: &Inventory,
    add: bool,
    row: impl Fn(String) -> kit::Row,
    cx: &Context<SplatRoot>,
) -> kit::Row {
    let id = item.id;
    let count = stack_count(stacks);
    let name = match item.quantity {
        0..=1 => item.name.clone(),
        n => format!("{n} × {}", item.name),
    };
    let fold = disclosure(item, inv).map(|label| {
        let toggle = move |root: &mut SplatRoot, _: &bool| {
            root.app.party.reader.inventory.toggle(id);
        };
        kit::FoldHeading::new(named("toggle", id), label, !inv.collapsed(id))
            .on_toggle(kit::on_edit(cx, toggle))
    });
    let add = item.bag().filter(|_| add).map(|bag| {
        let label = format!("Add item to {}", bag.name);
        kit::IconButton::new(named("add", id), icons::ADD, label).on_click(cx.listener(
            move |root, _, _, cx| {
                cx.stop_propagation();
                add_item(root, Some(bag.clone()));
                cx.notify();
            },
        ))
    });
    let color = if stacks == 0 {
        colors().muted
    } else {
        colors().text
    };
    let line = row(format!("{name} · {count}")).height(Density::Read.row());
    TreeRow::Fold(fold)
        .compact(line, 0)
        .child(kit::text::one_line(Type::Name, color, name).min_w_0())
        .child(kit::secondary_text(count).flex_none())
        .child(div().flex_1().min_w_0().child(kit::rule()))
        .child(div().w(kit::IconButton::SIZE).flex_none().children(add))
}

/// A stack's name and detail. A search result also names its place.
fn stack_line(item: &Item, inv: &Inventory, row: impl Fn(String) -> kit::Row) -> kit::Row {
    let c = colors();
    let query = inv.query().trim().to_lowercase();
    let place = item.place();
    let found_in_bag = item.location.is_some() && place.to_lowercase().contains(&query);
    let place_shows = !query.is_empty() && !found_in_bag;
    let why = item.blocked.as_deref();
    let why = why.map(|why| why.split('.').next().unwrap_or(why));
    let detail = match why {
        Some(why) if place_shows => format!("{place} · {why}"),
        Some(why) => why.to_owned(),
        None if place_shows => place.to_owned(),
        None => item.detail.clone(),
    };
    let (name, facts) = (&item.name, &item.detail);
    let line = row(format!("{} × {name} in {place} · {facts}", item.quantity)).height(MIN_TARGET);
    let nested = !place_shows && inv.containers() > 0;
    let (line, indent) = if nested {
        (TreeRow::Fold(None).compact(line, 1), Pixels::ZERO)
    } else {
        (line, S)
    };
    let warning = why.map(|_| kit::icon(icons::WARN, Type::Body, c.result.warning));
    let color = if why.is_some() {
        c.result.warning
    } else {
        c.muted
    };
    let shown = !detail.is_empty();
    let detail = kit::text::one_line(Type::Small, color, detail).max_w(px(168.0));
    line.child(
        kit::h_flex()
            .flex_1()
            .min_w_0()
            .pl(indent)
            .gap(S)
            .child(kit::text::one_line(Type::Body, c.text, name.clone()).min_w_0())
            .children(warning)
            .children(shown.then_some(detail)),
    )
}

fn stepper(
    item: &Item,
    staged: Option<u32>,
    inv: &Inventory,
    well: Pixels,
    keys: &kit::Keys<SplatRoot>,
    at: usize,
    cx: &Context<SplatRoot>,
) -> impl IntoElement + use<> {
    let stage = item.clone();
    let change = move |root: &mut SplatRoot, amount: &Result<i64, String>| {
        let inv = &mut root.app.party.reader.inventory;
        let first = inv.adjustment().is_none();
        inv.review_stack(stage.clone(), amount);
        let state = &root.pages.party.inventory;
        // Keep the stepper above the new confirmation line.
        if first
            && inv.adjustment().is_some()
            && let Some(list) = &state.list
            && let Some(row) = list.bounds_for_item(state.keys.line_for(at))
        {
            let bottom = row.bottom() + Density::Read.control() + XS * 2. + S;
            list.scroll_by((bottom - list.viewport_bounds().bottom()).max(px(0.)));
        }
    };
    let stepper = kit::Stepper::new(
        named("amount", item.id),
        format!("{} count in {}", item.name, item.place()),
        staged.unwrap_or(item.quantity).into(),
        0..=u32::MAX.into(),
    )
    .well(well)
    .compact()
    .review(inv.rejected_count(), kit::on_edit(cx, change));
    let keys = keys.clone();
    div()
        .id(named("controls", item.id))
        .flex_none()
        .child(stepper)
        // The well takes the press: make this stack active first, so that a key keeps the well.
        .capture_any_mouse_down(
            cx.listener(move |root, event: &gpui::MouseDownEvent, _, _| {
                if event.button == gpui::MouseButton::Left {
                    keys.track_active(root, at);
                }
            }),
        )
        .on_click(|_, _, cx| cx.stop_propagation())
}

/// The question about a count typed in a row.
fn confirm_count(
    item: &Item,
    left: u32,
    inv: &Inventory,
    waits: Option<&'static str>,
    cx: &Context<SplatRoot>,
) -> impl IntoElement + use<> {
    const WRONG: &str = "Correct the count first.";
    let rejected = inv.rejected_count().is_some();
    let place = item.place();
    let (words, action) = if rejected {
        let words = format!("{} in {place} · {WRONG}", item.name);
        (words, Button::primary("stock-save", "Set count"))
    } else {
        let words = format!("{} in {place} · {} → {left}", item.name, item.quantity);
        let action = if left == 0 {
            Button::destructive("stock-save", format!("Remove all {}", item.quantity))
        } else {
            Button::primary("stock-save", format!("Set to {left}"))
        };
        (words, action)
    };
    let shown = Change::Leave(item.clone(), left);
    let action = action
        .density(Density::Read)
        .blocked(waits.or(rejected.then_some(WRONG)))
        .on_click(cx.listener(move |root, _, window, cx| send(root, &shown, window, cx)));
    let cancel = Button::quiet("stock-cancel", "Cancel")
        .density(Density::Read)
        .on_click(cx.listener(|root, _, window, cx| cancel(root, window, cx)));
    let controls = kit::wrapping_row()
        .px(S)
        .py(XS)
        .gap(S)
        .child(kit::secondary_text(words))
        .child(kit::button::inline_form_actions(cancel, action));
    kit::v_flex()
        .flex_none()
        .child(kit::rule())
        .children((!rejected).then(|| kit::help(WARNING)))
        .child(controls)
}

fn question(
    review: &Review,
    bags: &[Bag],
    waits: Option<&'static str>,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> kit::Dialog {
    let change = &review.change;
    let name = change.name();
    let held = match change {
        Change::Leave(item, _) => item.blocked.as_ref(),
        Change::Add(..) => None,
    };
    let (title, keep) = match change {
        _ if held.is_some() => ("Item details".to_owned(), "Close"),
        Change::Add(..) => (format!("Add {name} to party inventory?"), "Cancel"),
        Change::Leave(..) => {
            let title = format!("Remove {name} from party inventory?");
            (title, "Keep the item")
        }
    };
    let dialog = kit::Dialog::new("inventory-question", title)
        .on_escape(kit::on_window_act(cx, cancel))
        .action(
            Button::secondary("inventory-cancel", keep)
                .on_click(cx.listener(|root, _, window, cx| cancel(root, window, cx))),
        );
    let (dialog, mut blocked) = match change {
        Change::Add(..) => destination(dialog, change, bags, cx),
        Change::Leave(item, _) => (stack_facts(dialog, item), None),
    };
    if let Some(reason) = held {
        return dialog.child(kit::help(reason.clone()));
    }
    let rejected = review.rejected.as_deref();
    blocked = waits
        .filter(|_| blocked.is_none())
        .or(blocked)
        .or(rejected.map(|_| "Correct the quantity first."));
    let send_button = match change {
        Change::Add(..) if rejected.is_some() => Button::primary("inventory-send", "Add"),
        Change::Add(..) => Button::primary("inventory-send", format!("Add {}", change.pieces())),
        Change::Leave(..) if change.limit() == 1 || rejected.is_some() => {
            Button::destructive("inventory-send", "Remove item")
        }
        Change::Leave(..) => {
            let label = format!("Remove {} of {}", change.quantity(), change.limit());
            Button::destructive("inventory-send", label)
        }
    };
    let shown = change.clone();
    amount(dialog, review, window, cx)
        .child(kit::help(WARNING))
        .action(
            send_button
                .blocked(blocked)
                .on_click(cx.listener(move |root, _, window, cx| send(root, &shown, window, cx))),
        )
}

fn stack_facts(dialog: kit::Dialog, item: &Item) -> kit::Dialog {
    let c = colors();
    let summary = match item.contents {
        Some(n) => format!("Container · {}", stack_count(n)),
        None => format!("{} · Quantity {}", item.place(), item.quantity),
    };
    let name = kit::text(Type::Heading, c.text, item.name.clone());
    let printed = item.definition.as_ref().map(|d| d.detail.clone());
    let printed = printed.filter(|detail| !detail.is_empty());
    let detail = Some(item.detail.clone()).filter(|detail| !detail.is_empty());
    dialog
        .children(item.blocked.is_some().then_some(name))
        .child(kit::secondary_text(summary))
        .children(printed.map(kit::secondary_text))
        .children(detail.map(|detail| kit::text::one_line(Type::Small, c.muted, detail)))
}

/// Where a new item goes, and why it cannot go there.
fn destination(
    dialog: kit::Dialog,
    change: &Change,
    bags: &[Bag],
    cx: &Context<SplatRoot>,
) -> (kit::Dialog, Option<&'static str>) {
    let Change::Add(d, _, selected) = change else {
        return (dialog, None);
    };
    let dialog = dialog.child(kit::secondary_text(d.detail.clone()));
    if d.loose_only() {
        let switch = selected.is_some().then(|| {
            Button::secondary("inventory-loose", "Switch to Loose items")
                .on_click(kit::clicked(cx, |root| {
                    root.app.party.reader.inventory.destination(None)
                }))
        });
        let blocked = switch.as_ref().map(|_| "Choose Loose items first.");
        let help = kit::help("Containers and packs go in Loose items.");
        return (dialog.children(switch).child(help), blocked);
    }
    if bags.is_empty() && selected.is_none() {
        return (dialog, None);
    }
    let bag_choices = bags.iter().map(|bag| (Some(bag.clone()), bag.name.clone()));
    let choices = std::iter::once((None, "Loose items".to_owned())).chain(bag_choices);
    let menu = kit::Dropdown::keyed(
        "inventory-destination",
        "Put in",
        choices,
        Some(selected.clone()),
    )
    .placeholder("Choose a new destination")
    .on_select(kit::on_edit(cx, |root, bag: &Option<Bag>| {
        root.app.party.reader.inventory.destination(bag.clone());
    }));
    let gone = selected.as_ref().is_some_and(|bag| !bags.contains(bag));
    (
        dialog.child(kit::field("Put in", None, None, menu)),
        gone.then_some("This container changed. Choose where to put the item."),
    )
}

fn amount(
    dialog: kit::Dialog,
    review: &Review,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> kit::Dialog {
    let change = &review.change;
    let limit = change.limit();
    let bundles = matches!(change, Change::Add(d, ..) if d.bundle > 1);
    let total = (bundles && review.rejected.is_none())
        .then(|| kit::secondary_text(format!("{} items in total", change.pieces())));
    let dialog = dialog.children(total);
    if matches!(change, Change::Leave(item, _) if item.whole_only()) {
        return dialog.child(kit::help("Remove all copies of this custom item together."));
    }
    if limit <= 1 {
        return dialog;
    }
    let label = if bundles { "Bundles" } else { "Quantity" };
    let well = kit::stepper::well_for(window, kit::stepper::digits(limit.into()).max(2));
    let count = change.quantity().into();
    let review_count = |root: &mut SplatRoot, amount: &Result<i64, String>| {
        root.app.party.reader.inventory.review_quantity(amount);
    };
    let stepper = kit::Stepper::new("inventory-count", label, count, 1..=limit.into())
        .well(well)
        .review(review.rejected.as_deref(), kit::on_edit(cx, review_count));
    let beside = if matches!(change, Change::Add(..)) {
        kit::secondary_text("Up to 10 at a time").into_any_element()
    } else {
        let all = move |root: &mut SplatRoot| {
            root.app
                .party
                .reader
                .inventory
                .review_quantity(&Ok(limit.into()));
        };
        let all = kit::clicked(cx, all);
        Button::quiet("inventory-all", "All copies")
            .on_click(all)
            .into_any_element()
    };
    let row = kit::h_flex().gap(S).child(kit::secondary_text(label));
    dialog.child(row.child(stepper).child(beside))
}
