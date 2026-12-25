//! The party inventory, beside the sheet or in its place.
use super::{Button, SplatRoot, icons, kit};
use crate::gui::kit::list::TreeRow;
use crate::gui::theme::{Density, LIST_MEASURE, MIN_TARGET, S, Type, XS, colors};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div, prelude::*, px,
};
use kit::{RowAction, RowCommand, RowIds, WithTooltip as _};
use splat_party::inventory::{Bag, Change, Definition, Inventory, Item, MOST, Review};
use splat_party::party_sync::Reader;

pub(super) const WARNING: &str =
    "This changes the party inventory on D&D Beyond. You cannot undo it in Splat.";

const LIMITS: &str = "Coins, moves to a character and custom items on D&D Beyond";

/// The key context of the pane.
pub(super) const PANE: &str = "PartyInventory";

#[derive(Default)]
pub(crate) struct State {
    campaign: Option<uuid::Uuid>,
    /// On screen: true in the place of the sheet, false beside it.
    pub(super) shown: Option<bool>,
    pub(super) keys: kit::KeyList,
    catalog: kit::KeyList,
    pub(super) stacks: kit::KeptIndex,
    pub(super) list: Option<gpui::ListState>,
    hovered: Option<u64>,
    pub(super) focus: bool,
}

pub(super) fn poll(root: &mut SplatRoot) {
    let state = &mut root.pages.party.inventory;
    let reader = &root.app.party.reader;
    if state.campaign != reader.local_scope() {
        *state = State {
            campaign: reader.local_scope(),
            ..State::default()
        };
    } else if !reader.inventory.open || root.app.page != crate::Page::Party {
        (state.shown, state.focus, state.hovered) = (None, false, None);
    }
}

pub(super) fn show(
    root: &mut SplatRoot,
    beside: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let covered = root.pages.party.reviewing || root.app.party.by_hand.form.is_some();
    let sheet = root.app.party_sheet_open;
    let inv = &root.app.party.reader.inventory;
    let shown = (inv.open && !covered && (beside || !sheet)).then_some(!sheet);
    let count = inv.visible();
    let before = std::mem::replace(&mut root.pages.party.inventory.shown, shown);
    let returned = shown == Some(true) && before != shown;
    if returned && key_list(root).active(count).is_some() {
        key_list(root).focus(window, cx);
    }
}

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

fn cancel(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.app.party.reader.inventory.cancel();
    key_list(root).focus(window, cx);
    cx.notify();
}

fn send(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let session = root.app.settings.campaign_session().1;
    let reader = &mut root.app.party.reader;
    if session.is_some_and(|session| reader.send_inventory(session, &root.ctx)) {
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
    if !inv.open || root.pages.party.inventory.shown.is_none() {
        return false;
    }
    if inv.adding() {
        leave_catalog(root, window, cx);
    } else {
        root.app.party.reader.inventory.close();
        root.pages.party.members.focus(window, cx);
        cx.notify();
    }
    true
}

pub(super) fn footer(root: &SplatRoot, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    let inv = &root.app.party.reader.inventory;
    let shown = root.pages.party.inventory.shown.is_some();
    let error = inv.error.as_ref().filter(|_| shown);
    let error = error.map(|error| kit::Message::new(kit::Tone::Error, error.clone()));
    let mut lines: Vec<_> = error
        .into_iter()
        .map(IntoElement::into_any_element)
        .collect();
    lines.extend(kit::acts(
        "inventory-acts",
        inv.acts.newest_first(),
        cx,
        |root| &mut root.app.party.reader.inventory,
        |inv| &mut inv.acts,
    ));
    lines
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
    let mut lines = count;
    let keys = if let Some(shown) = inv.catalog_matches() {
        let definitions = std::rc::Rc::new(Definitions(shown.clone()));
        kit::Keys::new(count, page, key_list, move |_| definitions.clone(), choose)
    } else if adding {
        kit::Keys::new(
            0,
            page,
            key_list,
            |_| std::rc::Rc::<kit::RowIndex>::default(),
            choose,
        )
    } else {
        let (shown, items) = inv.stacks();
        let index = state.stacks.of(shown, |shown| {
            let id = |place: &Option<usize>| Some(items[(*place)?].id.to_string().into());
            shown.iter().map(id).collect()
        });
        let columns = width >= px(760.0) && !filtered;
        let in_column = |i: usize| shown[i].is_some_and(|at| items[at].contents.is_none());
        lines = state.keys.two_columns(&index, columns, 12, in_column);
        let rows = index.clone();
        let keys = kit::Keys::new(count, page, key_list, move |_| index.clone(), choose)
            .commands(move |root, id| {
                rows.row_of(id)
                    .map_or_else(Vec::new, |at| commands(root, at))
            })
            .no_menus();
        if inv.containers() > 0 && !filtered {
            keys.tree(stock_node, |root, at, open| {
                let inv = &mut root.app.party.reader.inventory;
                let id = inv.stack(at).map(|item| item.id);
                if let Some(id) = id.filter(|id| inv.collapsed(*id) == open) {
                    inv.toggle(id);
                }
            })
        } else {
            keys
        }
    };
    let leave = kit::on_window_act(cx, |root, window, cx| {
        escape(root, window, cx);
    });
    let mut pane = kit::pane_step::form(gpui::KeyContext::parse(PANE).unwrap(), leave)
        .size_full()
        .max_w(LIST_MEASURE)
        .gap(S)
        .child(header(root, &keys, title, blocked, cx));
    let inv = &root.app.party.reader.inventory;
    if let Some(status) = blocked.filter(|_| inv.error.is_none()) {
        pane = pane.child(kit::secondary_text(status));
    }
    let waits = inv.progress().or(blocked);
    if let Some(review) = inv.question() {
        let dialog = question(review, inv, waits, window, cx);
        pane = pane.child(dialog.present(window, cx));
    }
    if count == 0 {
        if inv.progress().is_none() && inv.error.is_none() {
            let words = match adding {
                true => "D&D Beyond has no items available to add.",
                false => "The party inventory is empty.",
            };
            let searched = !inv.query().is_empty();
            let none = || kit::NoMatches::new(search_id(adding), "items", inv.query());
            pane = pane
                .children(searched.then(none))
                .children((!searched).then(|| kit::help(words)));
        }
    } else {
        pane = pane.child(rows(root, keys, title, (adding, wide, lines), window, cx));
    }
    pane.into_any_element()
}

fn search_id(adding: bool) -> &'static str {
    match adding {
        true => "inventory-find",
        false => "inventory-filter",
    }
}

fn header(
    root: &mut SplatRoot,
    keys: &kit::Keys<SplatRoot>,
    title: &'static str,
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
        Button::secondary("inventory-add", "Add item")
            .opens_form()
            .icon(icons::ADD)
            .blocked(blocked)
            .on_click(kit::clicked(cx, |root| add_item(root, None)))
    };
    let search = {
        let id = search_id(adding);
        let label = match adding {
            true => "Search D&D Beyond items",
            false => "Filter party inventory",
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
    };
    let inv = &root.app.party.reader.inventory;
    let bag = inv.catalog_bag();
    let detail = match bag.map(|bag| format!("Adding to {}", bag.name)) {
        None if !adding => stock_count(inv),
        bag => bag,
    };
    let c = colors();
    let detail = detail.map(|words| kit::text::one_line(Type::Small, c.muted, words).min_w_0());
    let title = kit::text(Type::Title, c.text, title).flex_none();
    let site = root.app.party.reader.remote_campaign();
    let site = site.filter(|_| !adding).map(|id| {
        let url = format!("https://www.dndbeyond.com/campaigns/{id}");
        let link = kit::Link::new("inventory-ddb", "Coins, moves ↗").small();
        let link = link.name(LIMITS).hint(LIMITS);
        link.on_click(move |_, _, cx| cx.open_url(&url))
    });
    let title = kit::h_flex()
        .gap(S)
        .child(title)
        .child(div().flex_1().min_w_0().children(detail))
        .children(site.map(|link| div().flex_none().child(link)));
    let act = kit::h_flex().gap(S).child(search).child(action);
    kit::v_flex().gap(XS).child(title).child(act)
}

fn stock_count(inv: &Inventory) -> Option<String> {
    let bags = inv.containers();
    let stacks = inv.count().filter(|n| *n > 0)? - bags;
    let words = [
        crate::design::count(stacks, "stack", "stacks"),
        crate::design::count(bags, "container", "containers"),
    ];
    let words = words.into_iter().filter(|words| !words.is_empty());
    Some(words.collect::<Vec<_>>().join(" · "))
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
    rows.child(list)
}

#[derive(Clone, Copy)]
enum StockAct {
    Fold { open: bool },
    Add,
    Details,
    Remove,
}

impl StockAct {
    fn run(self, item: &Item, root: &mut SplatRoot) {
        let inv = &mut root.app.party.reader.inventory;
        match self {
            Self::Fold { .. } => inv.toggle(item.id),
            Self::Add => add_item(root, item.bag()),
            Self::Details => inv.confirm(Change::Leave(item.clone(), item.quantity)),
            Self::Remove => inv.confirm(Change::Leave(item.clone(), 0)),
        }
    }
}

/// What the DM can do with a stack, and why not, for the row's controls, its keys and its menu.
fn stock_acts(item: &Item, reader: &Reader) -> Vec<(StockAct, String, Option<String>)> {
    let (name, waits) = (&item.name, reader.inventory_blocked().map(str::to_owned));
    let fold = container_open(item, &reader.inventory).map(|open| {
        let verb = if open { "Collapse" } else { "Expand" };
        (StockAct::Fold { open }, format!("{verb} {name}"), None)
    });
    let add = (StockAct::Add, format!("Add item to {name}"), waits.clone());
    let details = (StockAct::Details, "Details".into(), None);
    let blocked = item.blocked.clone().or(waits);
    let remove = (StockAct::Remove, "Remove".into(), blocked);
    let bag = fold.into_iter().chain(item.can_store.then_some(add));
    bag.chain([details, remove]).collect()
}

fn commands(root: &mut SplatRoot, at: usize) -> Vec<RowCommand<SplatRoot>> {
    let reader = &root.app.party.reader;
    let Some(item) = reader.inventory.stack(at) else {
        return Vec::new();
    };
    let command = |(act, label, blocked): (StockAct, String, _)| {
        let item = item.clone();
        let run = move |root: &mut SplatRoot, _: &mut Window, cx: &mut Context<SplatRoot>| {
            act.run(&item, root);
            cx.notify();
        };
        let command = match act {
            StockAct::Fold { .. } => RowCommand::menu(label, run),
            StockAct::Remove => {
                RowCommand::keyed(RowAction::Delete, label + "…", run).destructive()
            }
            _ => RowCommand::menu(label + "…", run),
        };
        command.blocked(blocked)
    };
    stock_acts(item, reader).into_iter().map(command).collect()
}

/// Enter shows the facts of any stack. A click leaves a row with a count or a + to its controls.
fn choose(
    root: &mut SplatRoot,
    at: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let reader = &mut root.app.party.reader;
    let free = reader.inventory_blocked().is_none();
    let inv = &mut reader.inventory;
    if inv.adding() {
        if let Some(definition) = inv.definition(at).filter(|_| free) {
            let bag = inv.catalog_bag().filter(|_| !definition.loose_only());
            inv.confirm(Change::Add(definition.clone(), 1, bag.cloned()));
        }
    } else if let Some(item) = inv.stack(at).cloned()
        && (window.last_input_was_keyboard() || !(item.can_store || item.can_adjust()))
    {
        StockAct::Details.run(&item, root);
    }
    cx.notify();
    true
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
    let id = named("row", format!("definition-{}-{}", d.kind, d.id));
    let active = root.pages.party.inventory.catalog.active(inv.visible()) == Some(at);
    let c = colors();
    let row = kit::Row::new(id, format!("{} · {hint} {holding} · Add…", d.name))
        .bind(keys, at, cx.weak_entity())
        .selected(active)
        .height(Density::Read.row())
        .child(
            kit::text::one_line(Type::Body, c.text, d.name.clone())
                .flex_1()
                .min_w_0(),
        )
        .child(
            kit::text::one_line(Type::Small, c.muted, hint.to_owned()).w(if wide {
                px(168.0)
            } else {
                px(104.0)
            }),
        )
        .child(
            kit::h_flex()
                .justify_end()
                .w(px(80.0))
                .flex_none()
                .child(kit::secondary_text(holding)),
        )
        .child(kit::text(Type::Small, c.muted, "Add…").flex_none());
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
    let row = |words: String| {
        kit::Row::new(named("row", id), words)
            .bind(keys, at, cx.weak_entity())
            .selected(active)
    };
    let line = if let Some(stacks) = item.contents {
        bag_line(&item, stacks, &root.app.party.reader, revealed, row, cx).into_any_element()
    } else {
        let amount = inv.amount(&item);
        let steps = root.app.party.reader.counts_blocked().is_none() && revealed;
        let digits = kit::stepper::digits(amount.into()).max(3);
        let well = kit::stepper::well_for_digit_width(digit, digits);
        let count = if steps && inv.browsing_items() && item.can_adjust() {
            stepper(&item, amount, well, keys, at, cx).into_any_element()
        } else {
            let count = kit::text(Type::Strong, colors().text, amount.to_string());
            kit::stepper::resting(well, item.can_adjust(), count).into_any_element()
        };
        let short = root.pages.party.inventory.keys.full_line_in_columns(at);
        stack_line(&item, amount, inv, row)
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

fn bag_line(
    item: &Item,
    stacks: usize,
    reader: &Reader,
    revealed: bool,
    row: impl Fn(String) -> kit::Row,
    cx: &Context<SplatRoot>,
) -> kit::Row {
    let id = item.id;
    let count = stack_count(stacks);
    let name = match item.quantity {
        0..=1 => item.name.clone(),
        n => format!("{n} × {}", item.name),
    };
    let (mut fold, mut add) = (None, None);
    for (act, label, blocked) in stock_acts(item, reader) {
        let item = item.clone();
        match act {
            StockAct::Fold { open } => {
                let toggle = kit::on_edit(cx, move |root, _: &bool| act.run(&item, root));
                let heading = kit::FoldHeading::new(named("toggle", id), label, open);
                fold = Some(heading.on_toggle(toggle));
            }
            StockAct::Add if revealed && blocked.is_none() => {
                let button = kit::IconButton::new(named("add", id), icons::ADD, label);
                add = Some(button.on_click(cx.listener(move |root, _, _, cx| {
                    cx.stop_propagation();
                    act.run(&item, root);
                    cx.notify();
                })));
            }
            _ => {}
        }
    }
    let color = if stacks == 0 {
        colors().muted
    } else {
        colors().text
    };
    let line = row(format!("{name} · {count}")).height(Density::Read.row());
    TreeRow::Fold(fold.map(Box::new))
        .compact(line, 0)
        .child(kit::text::one_line(Type::Name, color, name).min_w_0())
        .child(kit::secondary_text(count).flex_none())
        .child(div().flex_1().min_w_0().child(kit::rule()))
        .child(div().w(kit::IconButton::SIZE).flex_none().children(add))
}

fn stack_line(
    item: &Item,
    amount: u32,
    inv: &Inventory,
    row: impl Fn(String) -> kit::Row,
) -> kit::Row {
    let c = colors();
    let (name, facts, place) = (&item.name, &item.detail, item.place());
    let place_shows = !inv.query().trim().is_empty();
    let why = item.blocked.as_deref();
    let detail = match why {
        Some(why) => why,
        None if place_shows => place,
        None => facts,
    };
    // The first sentence leaves room for the name. The tooltip has the rest.
    let brief = why.and_then(|why| why.split('.').next()).unwrap_or(detail);
    let (brief, detail) = (brief.to_owned(), SharedString::from(detail.to_owned()));
    let line = row(format!("{} × {name} in {place} · {facts}", amount)).height(MIN_TARGET);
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
    let detail = kit::text::one_line(Type::Small, color, brief)
        .max_w(px(168.0))
        .id(named("detail", item.id))
        .with_tooltip(detail);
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
    amount: u32,
    well: Pixels,
    keys: &kit::Keys<SplatRoot>,
    at: usize,
    cx: &Context<SplatRoot>,
) -> impl IntoElement + use<> {
    let (stack, keys) = (item.clone(), keys.clone());
    let stepper = kit::Stepper::new(
        named("amount", item.id),
        format!("{} count in {}", item.name, item.place()),
        amount.into(),
        1..=u32::MAX.into(),
    )
    .well(well)
    .beside()
    .on_enter_or_leave(kit::on_edit(cx, move |root, left: &i64| {
        let inv = &mut root.app.party.reader.inventory;
        inv.set_count(&stack, *left as u32);
    }));
    div()
        .id(named("controls", item.id))
        .flex_none()
        .child(stepper)
        .capture_any_mouse_down(
            cx.listener(move |root, event: &gpui::MouseDownEvent, _, _| {
                if event.button == gpui::MouseButton::Left {
                    keys.track_active(root, at);
                }
            }),
        )
        .on_click(|_, _, cx| cx.stop_propagation())
}

fn question(
    review: &Review,
    inv: &Inventory,
    waits: Option<&'static str>,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> kit::Dialog {
    let change = &review.change;
    let name = change.name();
    let (title, keep) = match change {
        Change::Add(..) => (format!("Add {name} to party inventory?"), "Cancel"),
        Change::Leave(..) if change.only_facts() => (name.to_owned(), "Close"),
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
    let (dialog, blocked, button) = match change {
        Change::Leave(item, _) => {
            let dialog = stack_facts(dialog, item);
            if change.only_facts() {
                return dialog.children(item.blocked.clone().map(kit::help));
            }
            let label = match item.quantity {
                1 => "Remove item".to_owned(),
                n => format!("Remove all {n}"),
            };
            (dialog, None, Button::destructive("inventory-send", label))
        }
        Change::Add(d, count, bag) => {
            let dialog = dialog.child(kit::secondary_text(d.detail.clone()));
            let dialog = destination(dialog, d, bag.as_ref(), &inv.bags(), cx);
            let rejected = review.rejected.as_deref();
            let label =
                rejected.map_or_else(|| format!("Add {}", change.pieces()), |_| "Add".into());
            let total = (d.bundle > 1 && rejected.is_none())
                .then(|| kit::secondary_text(format!("{} items in total", change.pieces())));
            let label_of = if d.bundle > 1 { "Bundles" } else { "Quantity" };
            let stepper = kit::Stepper::new(
                "inventory-count",
                label_of,
                (*count).into(),
                1..=MOST.into(),
            )
            .well(kit::stepper::well_for(window, 2))
            .review(
                rejected,
                kit::on_edit(cx, |root, amount| {
                    root.app.party.reader.inventory.review_quantity(amount);
                }),
            );
            let row = kit::h_flex()
                .gap(S)
                .child(kit::secondary_text(label_of))
                .child(stepper);
            let row = row.child(kit::secondary_text(format!("Up to {MOST} at a time")));
            let blocked = rejected.map(|_| "Correct the quantity first.");
            let dialog = dialog.children(total).child(row);
            (dialog, blocked, Button::primary("inventory-send", label))
        }
    };
    dialog.child(kit::help(WARNING)).action(
        button
            .blocked(blocked.or(waits))
            .on_click(cx.listener(|root, _, window, cx| send(root, window, cx))),
    )
}

fn stack_facts(dialog: kit::Dialog, item: &Item) -> kit::Dialog {
    let summary = match item.contents {
        Some(n) => format!("Container · {}", stack_count(n)),
        None => format!("{} · Quantity {}", item.place(), item.quantity),
    };
    let printed = item.definition.as_ref().map(|d| d.detail.clone());
    let details = printed.into_iter().chain([item.detail.clone()]);
    let details = details.filter(|detail| !detail.is_empty());
    let lines = std::iter::once(summary).chain(details);
    dialog.children(lines.map(kit::secondary_text))
}

fn destination(
    dialog: kit::Dialog,
    d: &Definition,
    selected: Option<&Bag>,
    bags: &[Bag],
    cx: &Context<SplatRoot>,
) -> kit::Dialog {
    if d.loose_only() {
        return dialog.child(kit::help("Containers and packs go in Loose items."));
    }
    let bag_choices = bags.iter().map(|bag| (Some(bag.clone()), bag.name.clone()));
    let choices = std::iter::once((None, "Loose items".to_owned())).chain(bag_choices);
    let menu = kit::Dropdown::keyed(
        "inventory-destination",
        "Put in",
        choices,
        Some(selected.cloned()),
    )
    .on_select(kit::on_edit(cx, |root, bag: &Option<Bag>| {
        root.app.party.reader.inventory.destination(bag.clone());
    }));
    dialog.child(kit::field("Put in", None, None, menu))
}
