//! The inventory shares the sheet pane. A quantity stays local until the DM confirms it.
use super::{Button, SplatRoot, icons, kit};
use crate::gui::theme::{Density, L, LIST_MEASURE, S, Type, XS, colors};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div, prelude::*, px,
};
use kit::RowIds;
use splat_party::inventory::{Bag, Change, Inventory, Item, Pane};

pub(super) fn open(root: &mut SplatRoot) {
    root.app.party.by_hand.leave();
    if root.app.party.by_hand.form.is_some() {
        return;
    }
    if !root.app.party.reader.inventory.open() {
        root.pages.party.inventory.reset();
        root.pages.party.hovered_stack = None;
        root.pages.party.stock_list = None;
    }
    root.pages.party.sheet_open = false;
    root.pages.party.focus_inventory = false;
    root.app.party.reader.inventory.show(Pane::Items);
}

pub(super) fn close(root: &mut SplatRoot) {
    if root.app.party.reader.inventory.open() {
        root.app.party.reader.inventory.show(Pane::Closed);
        root.pages.party.inventory.reset();
        root.pages.party.hovered_stack = None;
        root.pages.party.stock_list = None;
        root.pages.party.focus_inventory = false;
    }
}

pub(crate) fn escape(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let inv = &root.app.party.reader.inventory;
    if !inv.open() {
        return false;
    }
    if inv.adjustment().is_some() {
        root.app.party.reader.inventory.cancel();
        root.pages.party.inventory.focus(window, cx);
    } else if inv.adding() {
        open(root);
        root.pages.party.inventory.focus(window, cx);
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
    if inv.open()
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
    if let Some(session) = root.app.settings.campaign_session().1 {
        root.app.party.reader.open_catalog(session, &root.ctx, bag);
        root.pages.party.catalog.reset();
        root.pages.party.hovered_stack = None;
        root.pages.party.focus_inventory = true;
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
    let heading = kit::text(Type::Title, colors().text, title);
    let action = if adding {
        Button::quiet("inventory-back", "Back to inventory")
            .icon(icons::HISTORY_BACK)
            .on_click(cx.listener(|root, _, window, cx| {
                open(root);
                root.pages.party.inventory.focus(window, cx);
                cx.notify();
            }))
    } else {
        Button::secondary("inventory-add", "Add item")
            .icon(icons::ADD)
            .blocked(blocked)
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
        ((list.viewport_bounds().size.height / Density::Read.row()).floor() as usize).max(1)
    } else {
        current.page(Density::Read.row(), 8)
    };
    let mut keys = kit::Keys::new(count, page, key_list, |root, at, _, cx| {
        choose(root, at, cx)
    });
    let mut lines = count;
    if let Some((shown, items)) = inv.stacks() {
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
        let commands = index.clone();
        keys = keys.rows(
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
                if root.app.party.reader.inventory_blocked().is_some() {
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
    let mut search = if adding || inv.count().is_some_and(|n| n > 8) || !inv.query().is_empty() {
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
            if adding {
                "Search items"
            } else if width < px(500.0) {
                "Filter party inventory"
            } else {
                "Filter items"
            },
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
        .focus_selected(std::mem::take(&mut root.pages.party.focus_inventory));
        Some(keys.field(field, cx))
    } else {
        None
    };
    let mut header = kit::wrapping_row().gap(S).justify_between();
    if adding || wide || search.is_none() {
        header = header.child(heading);
    }
    if (!adding || width >= px(368.0))
        && let Some(field) = search.take()
    {
        header = header.child(div().flex_1().min_w_0().child(field));
    }
    let mut pane = kit::v_flex()
        .size_full()
        .max_w(LIST_MEASURE)
        .gap(S)
        .child(header.child(action))
        .children(search);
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
    if let Pane::Confirm(change) = inv.pane() {
        pane = pane.child(question(
            change,
            inv.bags(),
            inv.progress().or(blocked),
            window,
            cx,
        ));
    }
    if count == 0 {
        if inv.progress().is_none() && inv.error.is_none() {
            pane = pane.child(kit::help(if !inv.query().is_empty() {
                "No items match this search."
            } else if adding {
                "D&D Beyond has no items available to add."
            } else {
                "The party inventory is empty."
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
        pane = pane.child(div().flex_1().min_h_0().child(list));
    }
    pane.into_any_element()
}

fn choose(root: &mut SplatRoot, at: usize, cx: &mut Context<SplatRoot>) {
    let reader = &mut root.app.party.reader;
    if let Some(choice) = reader.inventory.row(at)
        && (reader.inventory_blocked().is_none()
            || matches!(&choice, Change::Remove(item,_) if item.blocked.is_some()))
    {
        reader.inventory.confirm(choice);
        cx.notify();
    }
}

fn disclosure(item: &Item, inv: &Inventory) -> Option<(u64, String)> {
    if !inv.query().trim().is_empty() || item.contents.unwrap_or_default() == 0 {
        return None;
    }
    let verb = if inv.collapsed(item.id) {
        "Expand"
    } else {
        "Collapse"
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
    let keys = keys.clone();
    kit::Row::new(ElementId::Name(format!("inventory-row-{id}").into()), words)
        .listed(keys.listed())
        .selected(active)
        .height(Density::Read.row())
        .on_click(cx.listener(move |root, _, window, cx| keys.act(root, at, window, cx)))
}

fn with_action(line: kit::Row, id: &str, action: &'static str, active: bool) -> AnyElement {
    let group = SharedString::from(format!("inventory-hover-{id}"));
    let label = kit::text(Type::Small, colors().accent, action)
        .when(!active, |s| {
            s.invisible().group_hover(group.clone(), |s| s.visible())
        })
        .flex_none();
    div()
        .group(group)
        .child(line.child(label))
        .into_any_element()
}

fn stack_count(n: usize) -> String {
    match n {
        0 => "Empty".into(),
        1 => "1 stack".into(),
        _ => format!("{n} stacks"),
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
    let hint = if d.container {
        "Container".to_owned()
    } else if d.pack {
        "Pack".to_owned()
    } else {
        d.detail
    };
    let id = format!("definition-{}-{}", d.kind, d.id);
    let active = root.pages.party.catalog.active(inv.visible()) == Some(at);
    let holding = if held > 0 {
        format!("{held} in party")
    } else {
        String::new()
    };
    let words = format!("{} · {hint} {holding} · Add…", d.name);
    let line = listed(&id, words, keys, at, active, cx)
        .child(
            kit::text::one_line(Type::Body, colors().text, d.name)
                .flex_1()
                .min_w_0(),
        )
        .when(wide || held == 0, |line| {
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
    Some(with_action(line, &id, "Add…", active))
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
            .h(Density::Read.row())
            .px(S)
            .pl(S + Density::Read.control() + S)
            .pr(S + Density::Read.control() + S)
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
    let mut area = kit::v_flex()
        .id(ElementId::Name(format!("inventory-area-{id}").into()))
        .on_hover(kit::on_edit(cx, move |root, over: &bool| {
            let hovered = &mut root.pages.party.hovered_stack;
            if *over || *hovered == Some(id) {
                *hovered = over.then_some(id);
            }
        }));
    let action = if item.blocked.is_some() {
        "Details"
    } else {
        "Remove…"
    };
    if let Some(n) = item.contents {
        let bag = item.bag();
        let count = stack_count(n);
        let name = if item.quantity > 1 {
            format!("{} × {}", item.quantity, item.name)
        } else {
            item.name
        };
        let mut line = listed(
            &key,
            format!("{name} · {count} · {action}"),
            keys,
            at,
            active,
            cx,
        );
        if let Some((_, label)) = toggle {
            let icon = if inv.collapsed(id) {
                icons::NEXT
            } else {
                icons::DOWN
            };
            line = line.child(
                kit::IconButton::new(
                    ElementId::Name(format!("inventory-toggle-{id}").into()),
                    icon,
                    label,
                )
                .on_click(cx.listener(move |root, _, _, cx| {
                    cx.stop_propagation();
                    root.app.party.reader.inventory.toggle(id);
                    cx.notify();
                })),
            );
        } else {
            line = line.child(div().w(Density::Read.control()).flex_none());
        }
        let line = line
            .child(
                kit::text::one_line(Type::Name, if n == 0 { c.muted } else { c.text }, name)
                    .min_w_0(),
            )
            .child(kit::secondary_text(count).flex_none())
            .child(div().flex_1().min_w_0().child(kit::rule()))
            .child(div().w(Density::Read.control()).flex_none().when_some(
                bag.filter(|_| revealed && reader.inventory_blocked().is_none()),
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
            .when(at > 0, |group| group.pt(S))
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
    let detail = if location_only {
        place
    } else if blocked {
        "Unavailable"
    } else {
        &item.detail
    };
    let pending = inv
        .adjustment()
        .filter(|(stack, _)| stack.id == id)
        .map(|(_, n)| n);
    let editable = item.can_adjust()
        && reader.inventory_blocked().is_none()
        && (pending.is_some() || (matches!(inv.pane(), Pane::Items) && revealed));
    let mut line = listed(
        &key,
        format!(
            "{} × {} in {place} · {} · {action}",
            item.quantity, item.name, item.detail
        ),
        keys,
        at,
        active || pending.is_some(),
        cx,
    );
    let indent = if !location_only && inv.containers() > 0 {
        Density::Read.control() + S + L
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
                detail.to_owned(),
            )
            .max_w(px(168.0)),
        );
    }
    line = line.child(description);
    let count = pending.unwrap_or(item.quantity);
    let digits = kit::stepper::digits(count.into()).max(3);
    let well = digit * digits as f32 + S * 2. + XS;
    if editable {
        let stage = item.clone();
        let stepper = kit::Stepper::new(
            ElementId::Name(format!("inventory-amount-{id}").into()),
            format!("{} count in {place}", item.name),
            count.into(),
            0..=u32::MAX.into(),
        )
        .well(well)
        .on_change(kit::on_edit(cx, move |root, n: &i64| {
            let inv = &mut root.app.party.reader.inventory;
            let first = inv.adjustment().is_none();
            inv.adjust(stage.clone(), *n as u32);
            // Keep the new confirmation line in view even at the foot of the list.
            if first
                && inv.adjustment().is_some()
                && let Some(list) = &root.pages.party.stock_list
                && let Some(row) = list.bounds_for_item(root.pages.party.inventory.line_for(at))
            {
                let bottom = row.bottom() + Density::Read.control() + XS * 2.;
                list.scroll_by((bottom - list.viewport_bounds().bottom()).max(px(0.)));
            }
        }));
        let keys = keys.clone();
        line = line.child(
            div()
                .id(ElementId::Name(format!("stock-controls-{id}").into()))
                .flex_none()
                .child(stepper)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |root, _, _, _| {
                        // This pointer target is already visible. A keyboard reveal could move it
                        // between the press and release when the top row is partly scrolled out.
                        if let Some(list) = root.pages.party.stock_list.clone() {
                            let top = list.logical_scroll_top();
                            keys.set_active(root, at);
                            list.scroll_to(top);
                        }
                    }),
                )
                .on_click(|_, _, cx| cx.stop_propagation()),
        );
    } else {
        line = line.child(kit::stepper::resting(
            well,
            kit::h_flex()
                .ml(-L)
                .child(kit::text(Type::Small, c.faint, "×").w(L))
                .child(kit::text(Type::Strong, c.text, item.quantity.to_string())),
        ));
    }
    // Both rows have S padding and an S gap, so half the inner width plus the gap
    // leaves the same inset for the controls as in the first column of a long group.
    let short = root.pages.party.inventory.full_line_in_columns(at);
    if short {
        line = line.child(div().w(gpui::relative(0.5)).flex_none());
    }
    area = area.child(line);
    if let Some(target) = pending {
        area = area.child(confirm_count(
            &item,
            target,
            inv.progress().or(reader.inventory_blocked()),
            short,
            cx,
        ));
    }
    area.into_any_element()
}

fn confirm_count(
    item: &Item,
    target: u32,
    blocked: Option<&'static str>,
    short: bool,
    cx: &Context<SplatRoot>,
) -> impl IntoElement {
    let id = item.id;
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
    let action = if target == 0 {
        Button::destructive("stock-save", format!("Remove all {}", item.quantity))
    } else {
        Button::primary("stock-save", format!("Set to {target}"))
    }
    .density(Density::Read)
    .blocked(blocked)
    .on_click(cx.listener(move |root, _, window, cx| {
        if let Some((stack, count)) = root.app.party.reader.inventory.adjustment()
            && (stack.id, count) == (id, target)
            && let Some(session) = root.app.settings.campaign_session().1
        {
            root.app.party.reader.send_inventory(session, &root.ctx);
            root.pages.party.inventory.focus(window, cx);
            cx.notify();
        }
    }));
    kit::h_flex()
        .px(S)
        .py(XS)
        .gap(S)
        .child(
            kit::text::one_line(
                Type::Small,
                colors().muted,
                format!("{place} · {} → {target}", item.quantity),
            )
            .flex_1()
            .min_w_0(),
        )
        .child(
            kit::h_flex()
                .gap(if target == 0 { L } else { S })
                .child(cancel)
                .child(action),
        )
        .when(short, |line| {
            line.child(div().w(gpui::relative(0.5)).flex_none())
        })
}

fn question(
    change: &Change,
    bags: std::sync::Arc<[Bag]>,
    mut blocked: Option<&'static str>,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> kit::Dialog {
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
    let send = cx.listener(|root, _: &gpui::ClickEvent, window, cx| {
        if let Some(session) = root.app.settings.campaign_session().1 {
            root.pages.party.focus_inventory = root.app.party.reader.inventory.adding();
            root.app.party.reader.send_inventory(session, &root.ctx);
            if !root.pages.party.focus_inventory {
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
            Button::secondary("inventory-cancel", if details { "Close" } else { "Cancel" })
                .on_click(cx.listener(move |root, _, window, cx| cancel(root, window, cx))),
        )
        .when(details, |dialog| {
            dialog.child(kit::text(
                Type::Heading,
                colors().text,
                change.name().to_owned(),
            ))
        });
    if let Change::Remove(item, _) = change {
        let summary = match item.contents {
            Some(n) => format!("Container · {}", stack_count(n)),
            None => format!(
                "{} · {} in this stack",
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
        if d.container || d.pack {
            if selected.is_some() {
                blocked = Some("Use Add item from the inventory to add a container or pack.");
            }
            dialog = dialog.child(kit::help(
                "Containers and packs go directly in the party inventory.",
            ));
        } else if !bags.is_empty() || selected.is_some() {
            let chosen = match selected {
                None => Some(0),
                Some(bag) => bags.iter().position(|b| b == bag).map(|i| i + 1),
            };
            let choices = std::iter::once(("loose".to_owned(), "Loose items".to_owned()))
                .chain(bags.iter().map(|b| (b.id.to_string(), b.name.clone())));
            let destination =
                kit::Dropdown::keyed("inventory-destination", "Put in", choices, chosen)
                    .placeholder("Choose a new destination")
                    .on_select(kit::on_edit(cx, move |root, at: &usize| {
                        let bag = at.checked_sub(1).and_then(|i| bags.get(i)).cloned();
                        root.app.party.reader.inventory.destination(bag);
                    }));
            dialog = dialog.child(kit::field("Put in", None, None, destination));
            if chosen.is_none() {
                blocked = Some("This container changed. Choose where to put the item.");
            }
        }
    }
    let whole = matches!(change, Change::Remove(item, _) if item.whole_only());
    let bundles = matches!(change, Change::Add(d, ..) if d.bundle > 1);
    if bundles {
        dialog = dialog.child(kit::secondary_text(format!(
            "{} items in total",
            change.pieces()
        )));
    }
    let label = if bundles { "Bundles" } else { "Quantity" };
    if whole {
        dialog = dialog.child(kit::help("Custom items must be removed as a whole stack."));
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
                    .on_change(kit::on_edit(cx, |root, n: &i64| {
                        root.app.party.reader.inventory.set_quantity(*n as u32)
                    })),
                )
                .when(adding, |row| {
                    row.child(kit::secondary_text("Up to 10 at a time"))
                })
                .when(!adding, |row| {
                    row.child(
                        Button::quiet("inventory-all", "Whole stack")
                            .on_click(kit::clicked(cx, move |root| {
                                root.app.party.reader.inventory.set_quantity(limit)
                            })),
                    )
                }),
        );
    }
    dialog = dialog.child(kit::help(
        "This changes the shared inventory on D&D Beyond. You cannot undo it in Splat.",
    ));
    if adding {
        dialog.action(
            Button::primary("inventory-send", format!("Add {}", change.pieces()))
                .blocked(blocked)
                .on_click(send),
        )
    } else {
        dialog.destructive(
            Button::destructive(
                "inventory-send",
                if change.limit() == 1 {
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
