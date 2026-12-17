//! The inventory shares the sheet pane. A quantity stays local until the DM confirms it.
use super::{Button, SplatRoot, icons, kit};
use crate::gui::kit::list::TreeRow;
use crate::gui::theme::{Density, LIST_MEASURE, MIN_TARGET, S, Type, XS, colors};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div, prelude::*, px,
};
use kit::RowIds;
use splat_party::inventory::{Bag, Change, Inventory, InventorySend, Item, Visit};

pub(super) const WARNING: &str =
    "This changes the party inventory on D&D Beyond. You cannot undo it in Splat.";

#[derive(Default, PartialEq)]
pub(super) enum View {
    #[default]
    Closed,
    Hidden,
    BesideSheet,
    Selected,
}

impl View {
    pub(super) fn visible(&self) -> bool {
        matches!(self, Self::Selected | Self::BesideSheet)
    }
}

/// Observe a close even while the DM is on another page. A change of
/// campaign or account replaces the reader with a closed inventory.
pub(super) fn poll(root: &mut SplatRoot) {
    let state = &mut root.pages.party;
    if !root.app.party.reader.inventory.open() {
        if state.inventory_view != View::Closed {
            state.inventory_view = View::Closed;
            state.inventory = Default::default();
            state.catalog = Default::default();
            state.stacks = Default::default();
            state.stock_list = None;
            state.hovered_stack = None;
            state.focus_inventory = false;
        }
    } else if root.app.page != crate::Page::Party {
        state.inventory_view = View::Hidden;
    }
}

/// A sheet may temporarily take all the list's room without ending the visit.
pub(super) fn show(
    root: &mut SplatRoot,
    beside: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let inv = &root.app.party.reader.inventory;
    let state = &mut root.pages.party;
    state.inventory_view = if !inv.open() {
        View::Closed
    } else if state.review != super::Review::Closed || root.app.party.by_hand.form.is_some() {
        View::Hidden
    } else if root.app.party_sheet_open {
        if beside {
            View::BesideSheet
        } else {
            View::Hidden
        }
    } else {
        if state.inventory_view != View::Selected {
            let list = if inv.adding() {
                &state.catalog
            } else {
                &state.inventory
            };
            if list.active(inv.visible()).is_some() {
                list.focus(window, cx);
            }
        }
        View::Selected
    };
}

pub(super) fn open(root: &mut SplatRoot) {
    root.app.open_party_inventory();
}

fn leave_catalog(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.app.party.reader.inventory.visit(Visit::LeaveCatalog);
    root.app.party_sheet_open = false;
    root.pages.party.focus_inventory = false;
    root.pages.party.inventory.focus(window, cx);
}

pub(super) fn close(root: &mut SplatRoot) {
    root.app.party.reader.inventory.visit(Visit::Close);
}

pub(crate) fn escape(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let inv = &root.app.party.reader.inventory;
    if !inv.open() || !root.pages.party.inventory_view.visible() {
        return false;
    }
    if inv.adjustment().is_some() {
        root.app.party.reader.inventory.cancel();
        root.pages.party.inventory.focus(window, cx);
    } else if inv.adding() {
        leave_catalog(root, window, cx);
    } else {
        close(root);
        root.pages.party.members.focus(window, cx);
    }
    cx.notify();
    true
}

pub(super) fn footer(root: &SplatRoot, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    let inv = &root.app.party.reader.inventory;
    let mut lines = Vec::new();
    if root.pages.party.inventory_view.visible()
        && let Some(error) = &inv.error
    {
        lines.push(kit::Message::new(kit::Tone::Error, error.clone()).into_any_element());
    }
    if let Some(result) = &inv.result {
        let (tone, words) = match result {
            Ok(words) => (kit::Tone::Success, words),
            Err(words) => (kit::Tone::Warning, words),
        };
        lines.push(
            kit::Message::new(tone, words.clone())
                .dismiss(
                    kit::IconButton::new(
                        "inventory-dismiss",
                        icons::CLOSE,
                        "Dismiss inventory result",
                    )
                    .on_click(kit::clicked(cx, |root| {
                        root.app.party.reader.inventory.result = None
                    })),
                )
                .into_any_element(),
        );
    }
    lines
}

fn add_item(root: &mut SplatRoot, bag: Option<Bag>) {
    if let Some(session) = root.app.settings.campaign_session().1
        && root.app.party.reader.open_catalog(session, &root.ctx, bag)
    {
        root.pages.party.catalog = Default::default();
        root.pages.party.hovered_stack = None;
        root.pages.party.focus_inventory = true;
    }
}

/// The reader loads one immutable catalogue. A definition's place in that
/// source is stable, its position in the filtered list is not.
struct Definitions {
    shown: splat_content::matching::Shown,
    active: Option<usize>,
}

impl RowIds for Definitions {
    fn id(&self, row: usize) -> Option<SharedString> {
        Some(self.shown.at(row)?.to_string().into())
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        let place = id.parse().ok()?;
        // On an unchanged frame the active row still holds the same definition.
        self.active
            .filter(|&row| self.shown.at(row) == Some(place))
            .or_else(|| self.shown.row_of(place))
    }
}

pub(super) fn pane(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let inv = &root.app.party.reader.inventory;
    let adding = inv.adding();
    let count = inv.visible();
    let wide = width >= px(500.0);
    let blocked = root.app.party.reader.inventory_blocked();
    let title = if adding {
        "Add item"
    } else {
        "Party inventory"
    };
    let heading = kit::h_flex()
        .gap(S)
        .when(wide, |row| {
            row.child(kit::icon(icons::LOOT, Type::Heading, colors().muted))
        })
        .child(
            kit::v_flex()
                .child(kit::text(Type::Title, colors().text, title))
                .when(wide, |heading| {
                    heading.child(kit::secondary_text("D&D Beyond"))
                }),
        );
    let other_change = inv
        .adjustment()
        .is_some()
        .then_some("Confirm or cancel the count first.");
    let action = if adding {
        Button::quiet("inventory-back", "Inventory")
            .name("Back to inventory")
            .icon(icons::HISTORY_BACK)
            .on_click(cx.listener(|root, _, window, cx| {
                leave_catalog(root, window, cx);
                cx.notify();
            }))
    } else {
        Button::secondary("inventory-add", "Add item")
            .opens_form()
            .icon(icons::ADD)
            .blocked(other_change.or(blocked))
            .on_click(kit::clicked(cx, |root| add_item(root, None)))
    };
    fn key_list(root: &mut SplatRoot) -> &mut kit::KeyList {
        let state = &mut root.pages.party;
        if root.app.party.reader.inventory.adding() {
            &mut state.catalog
        } else {
            &mut state.inventory
        }
    }
    let state = &mut root.pages.party;
    let current = if adding {
        &state.catalog
    } else {
        &state.inventory
    };
    let page = if !adding && let Some(list) = &state.stock_list {
        ((list.viewport_bounds().size.height / MIN_TARGET).floor() as usize).max(1)
    } else {
        current.page(Density::Read.row(), 8)
    };
    let mut keys = kit::Keys::new(count, page, key_list, |root, at, _, cx| {
        choose(root, at, cx)
    });
    let mut lines = count;
    if let Some(shown) = inv.catalog_matches() {
        let definitions = std::rc::Rc::new(Definitions {
            shown: shown.clone(),
            active: current.active(count),
        });
        keys = keys.indexed(move |_| definitions.clone());
    } else if let Some((shown, items)) = inv.stacks() {
        let (index, changed) = state.stacks.of_changed(shown, |shown| {
            shown
                .iter()
                .map(|place| place.map(|i| SharedString::from(items[i].id.to_string())))
                .collect()
        });
        lines = state.inventory.two_columns(
            count,
            changed,
            width >= px(760.0) && inv.query().trim().is_empty(),
            12,
            |i| shown[i].is_some_and(|at| items[at].contents.is_none()),
        );
        if inv.containers() > 0 && inv.query().trim().is_empty() {
            keys = keys.tree(stock_node, |root, at, open| {
                let inv = &mut root.app.party.reader.inventory;
                if let Some(Change::Remove(item, _)) = inv.row(at)
                    && inv.collapsed(item.id) == open
                {
                    inv.toggle(item.id);
                }
            });
        }
        let commands = index.clone();
        keys = keys.rows_with_controls(
            move |_| index.clone(),
            move |root, id| {
                let Some(row) = commands.row_of(id) else {
                    return vec![];
                };
                let Some(Change::Remove(item, count)) = root.app.party.reader.inventory.row(row)
                else {
                    return vec![];
                };
                let mut commands = Vec::new();
                if let Some((id, label)) = disclosure(&item, &root.app.party.reader.inventory) {
                    commands.push(kit::RowCommand::menu(
                        label,
                        move |root: &mut SplatRoot, _, cx| {
                            root.app.party.reader.inventory.toggle(id);
                            cx.notify();
                        },
                    ));
                }
                if root.app.party.reader.inventory_blocked().is_some()
                    || root.app.party.reader.inventory.adjustment().is_some()
                {
                    return commands;
                }
                if let Some(bag) = item.bag() {
                    commands.push(kit::RowCommand::menu(
                        format!("Add item to {}…", bag.name),
                        move |root, _, cx| {
                            add_item(root, Some(bag.clone()));
                            cx.notify();
                        },
                    ));
                }
                if item.blocked.is_some() {
                    return commands;
                }
                let choice = Change::Remove(item, count);
                commands.push(
                    kit::RowCommand::keyed(
                        kit::RowAction::Delete,
                        "Remove…",
                        move |root: &mut SplatRoot, _, cx| {
                            root.app.party.reader.inventory.confirm(choice.clone());
                            cx.notify();
                        },
                    )
                    .destructive(),
                );
                commands
            },
        );
    }
    let search = if adding || inv.count().is_some_and(|n| n > 8) || !inv.query().is_empty() {
        let label = if adding {
            "Search D&D Beyond items"
        } else {
            "Filter party inventory"
        };
        let field = kit::TextField::search_for(
            if adding {
                "inventory-find"
            } else {
                "inventory-filter"
            },
            inv.query().to_owned(),
            label,
            "Find items…",
            cx,
            |root, words| {
                root.app.party.reader.inventory.filter(words);
                root.pages.party.hovered_stack = None;
                if !root.app.party.reader.inventory.adding() {
                    root.pages.party.stock_list = None;
                }
                key_list(root).reset();
            },
        )
        .clearable("party-inventory-clear", "Clear item search")
        .focus_selected(std::mem::take(&mut root.pages.party.focus_inventory));
        Some(keys.field(field, cx))
    } else {
        None
    };
    let mut header = kit::wrapping_row()
        .gap(S)
        .child(kit::button::flush_line([action]).w(px(120.0)).flex_none());
    if wide || search.is_none() {
        header = header.child(div().w(px(180.0)).flex_none().child(heading));
    }
    if let Some(field) = search {
        header = header.child(div().flex_1().min_w_0().child(field));
    }
    let mut pane = kit::v_flex()
        .size_full()
        .max_w(LIST_MEASURE)
        .gap(S)
        .child(header);
    if let Some(bag) = inv.catalog_bag() {
        pane = pane.child(kit::text::one_line(
            Type::Small,
            colors().muted,
            format!("Adding to {}", bag.name),
        ));
    }
    if let Some(status) = blocked.filter(|_| inv.error.is_none()) {
        pane = pane.child(kit::secondary_text(status));
    }
    if let Some(review) = inv.question() {
        let dialog = question(
            review,
            inv.proposal(),
            inv.bags(),
            inv.progress().or(blocked),
            window,
            cx,
        );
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
        let list_keys = keys.clone();
        let list = if adding {
            keys.fill(
                "inventory-catalog",
                title,
                root,
                cx.processor(move |root, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|at| catalog_row(root, &list_keys, at, wide, cx))
                        .collect::<Vec<_>>()
                }),
                cx,
            )
        } else {
            let list = root
                .pages
                .party
                .stock_list
                .get_or_insert_with(|| {
                    gpui::ListState::new(lines, gpui::ListAlignment::Top, px(400.0))
                })
                .clone();
            let old = list.item_count();
            if old != lines {
                let start = old.min(lines);
                list.splice(start..old, lines - start);
            }
            let digit = kit::measure::digit_width(window, Type::Body);
            keys.measured(
                "inventory-rows",
                title,
                root,
                &list,
                cx.processor(move |root, at, window, cx| {
                    stock_row(root, &list_keys, at, digit, window, cx)
                }),
                cx,
            )
        };
        let inv = &root.app.party.reader.inventory;
        let mut rows = div().flex_1().min_h_0();
        if !adding && inv.adjustment().is_some() {
            // Only the edited row can grow to show an invalid count.
            let extra = if inv.rejected_count().is_some() {
                Density::Read.row()
            } else {
                Pixels::ZERO
            };
            rows = rows.max_h(kit::KeyList::height_for_rows(MIN_TARGET, lines) + extra);
        }
        pane = pane.child(rows.child(list));
    }
    // The stepper stays in its row. Its question stays in view even when a
    // filter, a closed bag or a scroll hides that row.
    let inv = &root.app.party.reader.inventory;
    if let Some((item, target)) = inv.adjustment() {
        pane = pane.child(confirm_count(
            item,
            target,
            inv.proposal(),
            inv.progress().or(blocked),
            cx,
        ));
    }
    pane.into_any_element()
}

fn choose(root: &mut SplatRoot, at: usize, cx: &mut Context<SplatRoot>) {
    let reader = &mut root.app.party.reader;
    // Keys::act has already selected the row. Only the explicit Remove
    // command (including Delete) asks to remove an item.
    if reader.inventory.adjustment().is_none()
        && let Some(choice) = reader.inventory.row(at)
        && match &choice {
            Change::Add(..) => reader.inventory_blocked().is_none(),
            Change::Remove(item, _) => item.blocked.is_some(),
            Change::Set(..) => false,
        }
    {
        reader.inventory.confirm(choice);
    }
    cx.notify();
}

fn stock_node(root: &SplatRoot, at: usize) -> Option<kit::key_list::TreeNode> {
    let inv = &root.app.party.reader.inventory;
    let (shown, items) = inv.stacks()?;
    let item = &items[(*shown.get(at)?)?];
    Some(kit::key_list::TreeNode {
        parent: item
            .location
            .as_ref()
            .and_then(|bag| root.pages.party.stacks.row_of(&bag.id.to_string())),
        open: container_open(item, inv),
    })
}

fn container_open(item: &Item, inv: &Inventory) -> Option<bool> {
    (inv.query().trim().is_empty() && item.contents.unwrap_or_default() > 0)
        .then(|| !inv.collapsed(item.id))
}

fn disclosure(item: &Item, inv: &Inventory) -> Option<(u64, String)> {
    let verb = if container_open(item, inv)? {
        "Collapse"
    } else {
        "Expand"
    };
    Some((item.id, format!("{verb} {}", item.name)))
}

fn listed(
    id: &str,
    words: String,
    keys: &kit::Keys<SplatRoot>,
    at: usize,
    active: bool,
    cx: &Context<SplatRoot>,
) -> kit::Row {
    kit::Row::new(ElementId::Name(format!("inventory-row-{id}").into()), words)
        .bind(keys, at, cx.weak_entity())
        .selected(active)
        .height(Density::Read.row())
}

fn stack_count(n: usize) -> String {
    match n {
        0 => "Empty".into(),
        _ => crate::design::count(n, "stack", "stacks"),
    }
}

fn catalog_row(
    root: &SplatRoot,
    keys: &kit::Keys<SplatRoot>,
    at: usize,
    wide: bool,
    cx: &Context<SplatRoot>,
) -> Option<AnyElement> {
    let inv = &root.app.party.reader.inventory;
    let Change::Add(d, ..) = inv.row(at)? else {
        return None;
    };
    let held = inv.held(&d);
    let loose_only = d.loose_only() && inv.catalog_bag().is_some();
    let hint = if loose_only {
        "Loose items only".to_owned()
    } else if d.container {
        "Container".to_owned()
    } else if d.pack {
        "Pack".to_owned()
    } else {
        d.detail
    };
    let id = format!("definition-{}-{}", d.kind, d.id);
    let active = root.pages.party.catalog.active(inv.visible()) == Some(at);
    let holding = if held > 0 {
        crate::design::count(held as usize, "copy", "copies")
    } else {
        String::new()
    };
    let action = if loose_only { "Choose…" } else { "Add…" };
    let words = format!("{} · {hint} {holding} · {action}", d.name);
    let line = listed(&id, words, keys, at, active, cx)
        .child(
            kit::text::one_line(Type::Body, colors().text, d.name)
                .flex_1()
                .min_w_0(),
        )
        .when(wide || held == 0 || loose_only, |line| {
            line.child(
                kit::text::one_line(Type::Small, colors().muted, hint).w(if wide {
                    px(168.0)
                } else {
                    px(104.0)
                }),
            )
        })
        .child(
            kit::h_flex()
                .justify_end()
                .w(px(80.0))
                .flex_none()
                .child(kit::secondary_text(holding)),
        );
    Some(
        line.child(kit::text(Type::Small, colors().accent, action).flex_none())
            .into_any_element(),
    )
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
    let reader = &root.app.party.reader;
    let inv = &reader.inventory;
    let c = colors();
    let Some(choice) = inv.row(at) else {
        return kit::h_flex()
            .h(MIN_TARGET)
            .px(S + TreeRow::Fold(None).inset(0))
            .gap(S)
            .child(kit::text(Type::Name, c.text, "Loose items"))
            .child(div().flex_1().child(kit::rule()))
            .into_any_element();
    };
    let Change::Remove(item, _) = choice else {
        return div().into_any_element();
    };
    let toggle = disclosure(&item, inv);
    let id = item.id;
    let key = id.to_string();
    let revealed = root.pages.party.hovered_stack == Some(id)
        || (active
            && (window.last_input_was_keyboard() || root.pages.party.hovered_stack.is_none()));
    let area = kit::v_flex()
        .id(ElementId::Name(format!("inventory-area-{id}").into()))
        .on_hover(kit::on_edit(cx, move |root, over: &bool| {
            let hovered = &mut root.pages.party.hovered_stack;
            if *over || *hovered == Some(id) {
                *hovered = over.then_some(id);
            }
        }));
    let action = if item.blocked.is_some() {
        " · Details"
    } else {
        ""
    };
    if let Some(n) = item.contents {
        let bag = item.bag();
        let count = stack_count(n);
        let name = if item.quantity > 1 {
            format!("{} × {}", item.quantity, item.name)
        } else {
            item.name
        };
        let line = listed(
            &key,
            format!("{name} · {count}{action}"),
            keys,
            at,
            active,
            cx,
        );
        let fold = toggle.map(|(_, label)| {
            kit::FoldHeading::new(
                ElementId::Name(format!("inventory-toggle-{id}").into()),
                label,
                !inv.collapsed(id),
            )
            .on_toggle(cx.listener(move |root, _, _, cx| {
                root.app.party.reader.inventory.toggle(id);
                cx.notify();
            }))
        });
        let line = TreeRow::Fold(fold).compact(line, 0);
        let line = line
            .child(
                kit::text::one_line(Type::Name, if n == 0 { c.muted } else { c.text }, name)
                    .min_w_0(),
            )
            .child(kit::secondary_text(count).flex_none())
            .child(div().flex_1().min_w_0().child(kit::rule()))
            .child(div().w(kit::IconButton::SIZE).flex_none().when_some(
                bag.filter(|_| {
                    revealed && reader.inventory_blocked().is_none() && inv.adjustment().is_none()
                }),
                |slot, bag| {
                    slot.child(
                        kit::IconButton::new(
                            ElementId::Name(format!("inventory-add-{id}").into()),
                            icons::ADD,
                            format!("Add item to {}", bag.name),
                        )
                        .on_click(cx.listener(move |root, _, _, cx| {
                            cx.stop_propagation();
                            add_item(root, Some(bag.clone()));
                            cx.notify();
                        })),
                    )
                },
            ));
        return area
            .when(at > 0, |group| group.pt(XS))
            .child(line)
            .into_any_element();
    }
    let query = inv.query().trim().to_lowercase();
    let place = item
        .location
        .as_ref()
        .map_or("Loose items", |b| b.name.as_str());
    let location_only =
        !query.is_empty() && (item.location.is_none() || !place.to_lowercase().contains(&query));
    let blocked = item.blocked.is_some();
    let detail = if let Some(reason) = &item.blocked {
        let why = reason.split('.').next().unwrap_or(reason);
        if location_only {
            format!("{place} · {why}")
        } else {
            why.to_owned()
        }
    } else if location_only {
        place.to_owned()
    } else {
        item.detail.clone()
    };
    let pending = inv
        .adjustment()
        .filter(|(stack, _)| stack.id == id)
        .map(|(_, n)| n);
    let editable = item.can_adjust()
        && reader.inventory_blocked().is_none()
        && (pending.is_some() || (inv.browsing_items() && revealed));
    let mut line = listed(
        &key,
        format!(
            "{} × {} in {place} · {}{action}",
            item.quantity, item.name, item.detail
        ),
        keys,
        at,
        active || pending.is_some(),
        cx,
    )
    .height(MIN_TARGET);
    let indent = if !location_only && inv.containers() > 0 {
        line = TreeRow::Fold(None).compact(line, 1);
        Pixels::ZERO
    } else {
        S
    };
    let mut description = kit::h_flex()
        .flex_1()
        .min_w_0()
        .pl(indent)
        .gap(S)
        .child(kit::text::one_line(Type::Body, c.text, item.name.clone()).min_w_0());
    if !detail.is_empty() {
        if blocked {
            description = description.child(kit::icon(icons::WARN, Type::Body, c.result.warning));
        }
        description = description.child(
            kit::text::one_line(
                Type::Small,
                if blocked { c.result.warning } else { c.muted },
                detail,
            )
            .max_w(px(168.0)),
        );
    }
    line = line.child(description);
    let count = pending.unwrap_or(item.quantity);
    let digits = kit::stepper::digits(count.into()).max(3);
    let well = kit::stepper::well_for_digit_width(digit, digits);
    if editable {
        if inv.rejected_count().is_some() {
            // Keep the warning below the well inside its measured list row.
            line = line.grows();
        }
        let stage = item.clone();
        let stepper = kit::Stepper::new(
            ElementId::Name(format!("inventory-amount-{id}").into()),
            format!("{} count in {place}", item.name),
            count.into(),
            0..=u32::MAX.into(),
        )
        .well(well)
        .compact()
        .review(
            inv.rejected_count(),
            kit::on_edit(cx, move |root, amount| {
                let inv = &mut root.app.party.reader.inventory;
                let first = inv.adjustment().is_none();
                inv.review_stack(stage.clone(), amount);
                // Keep the stepper above the new confirmation line.
                if first
                    && inv.adjustment().is_some()
                    && let Some(list) = &root.pages.party.stock_list
                    && let Some(row) = list.bounds_for_item(root.pages.party.inventory.line_for(at))
                {
                    let bottom = row.bottom() + Density::Read.control() + XS * 2. + S;
                    list.scroll_by((bottom - list.viewport_bounds().bottom()).max(px(0.)));
                }
            }),
        );
        let keys = keys.clone();
        line = line.child(
            div()
                .id(ElementId::Name(format!("stock-controls-{id}").into()))
                .flex_none()
                .child(stepper)
                // The well owns the press. Mark this stack active before it stops
                // propagation so the first key can end hover without hiding the well.
                .capture_any_mouse_down(cx.listener(
                    move |root, event: &gpui::MouseDownEvent, _, _| {
                        if event.button == gpui::MouseButton::Left {
                            keys.track_active(root, at);
                        }
                    },
                ))
                .on_click(|_, _, cx| cx.stop_propagation()),
        );
    } else {
        line = line.child(kit::stepper::resting(
            well,
            item.can_adjust(),
            kit::text(Type::Strong, c.text, item.quantity.to_string()),
        ));
    }
    // Both rows have S padding and an S gap, so half the inner width plus the gap
    // leaves the same inset for the controls as in the first column of a long group.
    let short = root.pages.party.inventory.full_line_in_columns(at);
    if short {
        line = line.child(div().w(gpui::relative(0.5)).flex_none());
    }
    area.child(line).into_any_element()
}

fn confirm_count(
    item: &Item,
    target: u32,
    shown: Option<InventorySend>,
    blocked: Option<&'static str>,
    cx: &Context<SplatRoot>,
) -> impl IntoElement {
    let rejected = shown.is_none();
    let place = item
        .location
        .as_ref()
        .map_or("Loose items", |bag| bag.name.as_str());
    let cancel = Button::quiet("stock-cancel", "Cancel")
        .density(Density::Read)
        .on_click(cx.listener(|root, _, window, cx| {
            root.app.party.reader.inventory.cancel();
            root.pages.party.inventory.focus(window, cx);
            cx.notify();
        }));
    let action = if rejected {
        Button::primary("stock-save", "Set count")
    } else if target == 0 {
        Button::destructive("stock-save", format!("Remove all {}", item.quantity))
    } else {
        Button::primary("stock-save", format!("Set to {target}"))
    }
    .density(Density::Read)
    .blocked(blocked.or_else(|| rejected.then_some("Correct the count first.")))
    .on_click(cx.listener(move |root, _, window, cx| {
        if let Some(shown) = &shown
            && let Some(session) = root.app.settings.campaign_session().1
            && root
                .app
                .party
                .reader
                .send_inventory(shown, session, &root.ctx)
        {
            root.pages.party.inventory.focus(window, cx);
            cx.notify();
        }
    }));
    let controls = kit::wrapping_row()
        .px(S)
        .py(XS)
        .gap(S)
        .child(kit::secondary_text(if rejected {
            format!("{} in {place} · Correct the count first.", item.name)
        } else {
            format!("{} in {place} · {} → {target}", item.name, item.quantity)
        }))
        .child(kit::button::inline_form_actions(cancel, action));
    kit::v_flex()
        .flex_none()
        .child(kit::rule())
        .when(!rejected, |column| column.child(kit::help(WARNING)))
        .child(controls)
}

fn question(
    review: &splat_party::inventory::Review,
    shown: Option<InventorySend>,
    bags: std::sync::Arc<[Bag]>,
    mut blocked: Option<&'static str>,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> kit::Dialog {
    let change = review.change.as_ref();
    let rejected = review.rejected.as_deref();
    let cancel = |root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>| {
        let inv = &mut root.app.party.reader.inventory;
        inv.cancel();
        if inv.adding() {
            root.pages.party.catalog.focus(window, cx);
        } else {
            root.pages.party.inventory.focus(window, cx);
        }
        cx.notify();
    };
    let escape = cx.listener(move |root, _: &(), window, cx| cancel(root, window, cx));
    let send = cx.listener(move |root, _: &gpui::ClickEvent, window, cx| {
        if let Some(shown) = &shown
            && let Some(session) = root.app.settings.campaign_session().1
            && root
                .app
                .party
                .reader
                .send_inventory(shown, session, &root.ctx)
        {
            // Return to the initiating list. Escape can then leave the catalogue
            // without first clearing its search.
            if root.app.party.reader.inventory.adding() {
                root.pages.party.catalog.focus(window, cx);
            } else {
                root.pages.party.inventory.focus(window, cx);
            }
            cx.notify();
        }
    });
    let adding = matches!(change, Change::Add(..));
    let details = matches!(change, Change::Remove(item,_) if item.blocked.is_some());
    let title = if details {
        "Item details".to_owned()
    } else if adding {
        format!("Add {} to party inventory?", change.name())
    } else {
        format!("Remove {} from party inventory?", change.name())
    };
    let mut dialog = kit::Dialog::new("inventory-question", title)
        .on_escape(move |window, cx| escape(&(), window, cx))
        .action(
            Button::secondary(
                "inventory-cancel",
                if details {
                    "Close"
                } else if adding {
                    "Cancel"
                } else {
                    "Keep the item"
                },
            )
            .on_click(cx.listener(move |root, _, window, cx| cancel(root, window, cx))),
        );
    if details {
        dialog = dialog.child(kit::text(
            Type::Heading,
            colors().text,
            change.name().to_owned(),
        ));
    }
    if let Change::Remove(item, _) = change {
        let summary = match item.contents {
            Some(n) => format!("Container · {}", stack_count(n)),
            None => format!(
                "{} · Quantity {}",
                item.location.as_ref().map_or("Loose items", |b| &b.name),
                item.quantity
            ),
        };
        dialog = dialog.child(kit::secondary_text(summary));
        if let Some(d) = &item.definition
            && !d.detail.is_empty()
        {
            dialog = dialog.child(kit::secondary_text(d.detail.clone()));
        }
        if !item.detail.is_empty() {
            dialog = dialog.child(kit::text::one_line(
                Type::Small,
                colors().muted,
                item.detail.clone(),
            ));
        }
        if let Some(reason) = &item.blocked {
            return dialog.child(kit::help(reason.clone()));
        }
    }
    if let Change::Add(d, _, selected) = change {
        dialog = dialog.child(kit::secondary_text(d.detail.clone()));
        if d.loose_only() {
            if selected.is_some() {
                blocked = Some("Choose Loose items first.");
                dialog = dialog.child(
                    Button::secondary("inventory-loose", "Switch to Loose items").on_click(
                        kit::clicked(cx, |root| {
                            root.app.party.reader.inventory.destination(None);
                        }),
                    ),
                );
            }
            dialog = dialog.child(kit::help("Containers and packs go in Loose items."));
        } else if !bags.is_empty() || selected.is_some() {
            let choices = std::iter::once((None, "Loose items".to_owned()))
                .chain(bags.iter().map(|b| (Some(b.clone()), b.name.clone())));
            let destination = kit::Dropdown::keyed(
                "inventory-destination",
                "Put in",
                choices,
                Some(selected.clone()),
            )
            .placeholder("Choose a new destination")
            .on_select(kit::on_edit(cx, |root, bag: &Option<Bag>| {
                root.app.party.reader.inventory.destination(bag.clone());
            }));
            dialog = dialog.child(kit::field("Put in", None, None, destination));
            if selected.as_ref().is_some_and(|bag| !bags.contains(bag)) {
                blocked = Some("This container changed. Choose where to put the item.");
            }
        }
    }
    let whole = matches!(change, Change::Remove(item, _) if item.whole_only());
    let bundles = matches!(change, Change::Add(d, ..) if d.bundle > 1);
    if bundles && rejected.is_none() {
        dialog = dialog.child(kit::secondary_text(format!(
            "{} items in total",
            change.pieces()
        )));
    }
    let label = if bundles { "Bundles" } else { "Quantity" };
    if whole {
        dialog = dialog.child(kit::help("Remove all copies of this custom item together."));
    } else if change.limit() > 1 {
        let limit = change.limit();
        dialog = dialog.child(
            kit::h_flex()
                .gap(S)
                .child(kit::secondary_text(label))
                .child(
                    kit::Stepper::new(
                        "inventory-count",
                        label,
                        change.quantity().into(),
                        1..=change.limit().into(),
                    )
                    .well(kit::stepper::well_for(
                        window,
                        kit::stepper::digits(limit.into()).max(2),
                    ))
                    .review(
                        rejected,
                        kit::on_edit(cx, |root, amount| {
                            root.app.party.reader.inventory.review_quantity(amount)
                        }),
                    ),
                )
                .when(adding, |row| {
                    row.child(kit::secondary_text("Up to 10 at a time"))
                })
                .when(!adding, |row| {
                    row.child(
                        Button::quiet("inventory-all", "All copies")
                            .on_click(kit::clicked(cx, move |root| {
                                root.app.party.reader.inventory.set_quantity(limit)
                            })),
                    )
                }),
        );
    }
    dialog = dialog.child(kit::help(WARNING));
    if rejected.is_some() {
        blocked = blocked.or(Some("Correct the quantity first."));
    }
    if adding {
        dialog.action(
            Button::primary(
                "inventory-send",
                if rejected.is_some() {
                    "Add".to_owned()
                } else {
                    format!("Add {}", change.pieces())
                },
            )
            .blocked(blocked)
            .on_click(send),
        )
    } else {
        dialog.action(
            Button::destructive(
                "inventory-send",
                if change.limit() == 1 || rejected.is_some() {
                    "Remove item".into()
                } else {
                    format!("Remove {} of {}", change.quantity(), change.limit())
                },
            )
            .blocked(blocked)
            .on_click(send),
        )
    }
}
