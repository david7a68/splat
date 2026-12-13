//! Shared equipment uses the sheet's space. Choosing a row only opens a question.
use super::{Button, SplatRoot, icons, kit};
use crate::gui::theme::{Density, HAIRLINE_WIDTH, LIST_MEASURE, S, Type, colors};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div, prelude::*, px,
};
use kit::RowIds;
use splat_party::inventory::{Bag, Change, Inventory, Pane};

pub(super) fn open(root: &mut SplatRoot) {
    root.app.party.by_hand.leave();
    if root.app.party.by_hand.form.is_some() {
        return;
    }
    if !root.app.party.reader.inventory.open() {
        root.pages.party.inventory.reset();
    }
    root.pages.party.sheet_open = false;
    root.pages.party.focus_inventory = false;
    root.app.party.reader.inventory.show(Pane::Items);
}

pub(super) fn close(root: &mut SplatRoot) {
    if root.app.party.reader.inventory.open() {
        root.app.party.reader.inventory.show(Pane::Closed);
        root.pages.party.inventory.reset();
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
    if inv.adding() {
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
    let heading = kit::heading(kit::Heading::Name(title), true);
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
            .on_click(kit::clicked(cx, |root| {
                if let Some(session) = root.app.settings.campaign_session().1 {
                    root.app.party.reader.open_catalog(session, &root.ctx);
                    root.pages.party.catalog.reset();
                    root.pages.party.focus_inventory = true;
                }
            }))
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
    let mut keys = kit::Keys::new(
        count,
        current.page(Density::Read.row(), 8),
        key_list,
        |root, at, _, cx| choose(root, at, cx),
    );
    if let Some((shown, items)) = inv.stacks() {
        let index = state.stacks.of(shown, |shown| {
            shown
                .iter()
                .map(|place| place.map(|i| SharedString::from(items[i].id.to_string())))
                .collect()
        });
        let commands = index.clone();
        keys = keys.rows(
            move |_| index.clone(),
            move |root, id| {
                let Some(row) = commands.row_of(id) else {
                    return vec![];
                };
                let Some(choice) = root.app.party.reader.inventory.row(row) else {
                    return vec![];
                };
                if let Some((id, label)) = disclosure(&choice, &root.app.party.reader.inventory) {
                    return vec![kit::RowCommand::menu(
                        label,
                        move |root: &mut SplatRoot, _, cx| {
                            root.app.party.reader.inventory.toggle(id);
                            cx.notify();
                        },
                    )];
                }
                if !matches!(&choice, Change::Remove(item,_) if item.blocked.is_none())
                    || root.app.party.reader.inventory_blocked().is_some()
                {
                    return vec![];
                }
                vec![
                    kit::RowCommand::keyed(
                        kit::RowAction::Delete,
                        "Remove…",
                        move |root: &mut SplatRoot, _, cx| {
                            root.app.party.reader.inventory.confirm(choice.clone());
                            cx.notify();
                        },
                    )
                    .destructive(),
                ]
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
            label,
            cx,
            |root, words| {
                root.app.party.reader.inventory.filter(words);
                key_list(root).reset();
            },
        )
        .focus_selected(std::mem::take(&mut root.pages.party.focus_inventory));
        Some(keys.field(field, cx))
    } else {
        None
    };
    let mut header = kit::wrapping_row().gap(S).justify_between().child(heading);
    if width >= px(570.0)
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
        let list = keys.fill(
            "inventory-rows",
            title,
            root,
            cx.processor(move |root, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|at| {
                        let Some(choice) = root.app.party.reader.inventory.row(at) else {
                            return band(
                                kit::h_flex()
                                    .h(Density::Read.row())
                                    .px(S)
                                    .gap(S)
                                    .child(slot(kit::icon(
                                        icons::phosphor::FOLDER,
                                        Type::Body,
                                        colors().accent,
                                    )))
                                    .child(kit::text(Type::Name, colors().text, "Loose items")),
                            );
                        };
                        let active = key_list(root).active(count) == Some(at);
                        row(
                            choice,
                            wide,
                            &root.app.party.reader.inventory,
                            active,
                            &list_keys,
                            at,
                            cx,
                        )
                    })
                    .collect::<Vec<_>>()
            }),
            cx,
        );
        pane = pane
            .child(kit::rule())
            .child(div().flex_1().min_h_0().child(list));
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

fn disclosure(choice: &Change, inv: &Inventory) -> Option<(u64, String)> {
    let Change::Remove(item, _) = choice else {
        return None;
    };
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

fn slot(child: impl IntoElement) -> impl IntoElement {
    kit::h_flex()
        .min_w(px(36.0))
        .flex_none()
        .justify_end()
        .child(child)
}

fn band(child: impl IntoElement) -> AnyElement {
    let c = colors();
    div()
        .relative()
        .bg(c.raised_hover)
        .child(child)
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h(HAIRLINE_WIDTH)
                .bg(c.field_border),
        )
        .into_any_element()
}

fn stack_count(n: usize) -> String {
    match n {
        0 => "Empty".into(),
        1 => "1 stack".into(),
        _ => format!("{n} stacks"),
    }
}

fn row(
    choice: Change,
    wide: bool,
    inv: &Inventory,
    active: bool,
    keys: &kit::Keys<SplatRoot>,
    at: usize,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let toggle = disclosure(&choice, inv);
    let name = choice.name().to_owned();
    let held = match &choice {
        Change::Add(d, ..) => inv.held(d),
        _ => 0,
    };
    let parent = choice.location().map(|b| b.name.clone());
    let filtered = !inv.query().is_empty()
        && !parent.as_ref().is_some_and(|name| {
            name.to_lowercase()
                .contains(&inv.query().trim().to_lowercase())
        });
    let container = matches!(&choice, Change::Remove(item,_) if item.contents.is_some());
    let (id, quantity, detail, action) = match choice {
        Change::Add(d, ..) => (
            format!("definition-{}-{}", d.kind, d.id),
            None,
            if d.container {
                "Container".to_owned()
            } else if d.pack {
                "Pack".to_owned()
            } else {
                d.detail
            },
            "Add…",
        ),
        Change::Remove(item, _) => {
            let detail = match item.contents {
                Some(0) if item.blocked.is_some() => "Unavailable".into(),
                Some(n) => stack_count(n),
                None if filtered => parent.clone().unwrap_or_else(|| "Loose items".into()),
                None if item.blocked.is_some() => "Unavailable".into(),
                None if !item.detail.is_empty() => item.detail,
                None => String::new(),
            };
            (
                item.id.to_string(),
                Some(item.quantity),
                detail,
                if item.blocked.is_some() {
                    "Details"
                } else {
                    "Remove…"
                },
            )
        }
    };
    let count = quantity.map_or_else(String::new, |q| format!("{q} ×"));
    let place = parent
        .as_ref()
        .map_or(String::new(), |p| format!(" in {p}"));
    let holding = if held > 0 {
        format!("{held} in party")
    } else {
        String::new()
    };
    let words = format!("{count} {name}{place} · {detail} {holding} · {action}");
    let keys = keys.clone();
    let group = SharedString::from(format!("inventory-hover-{id}"));
    let mut line = kit::Row::new(ElementId::Name(format!("inventory-row-{id}").into()), words)
        .listed(keys.listed())
        .selected(active)
        .height(Density::Read.row())
        .on_click(cx.listener(move |root, _, window, cx| keys.act(root, at, window, cx)));
    if let Some(n) = quantity {
        if let Some((id, label)) = toggle {
            let icon = if inv.collapsed(id) {
                icons::NEXT
            } else {
                icons::DOWN
            };
            line = line.child(slot(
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
            ));
        } else if container {
            line = line.child(slot(kit::icon(
                icons::phosphor::FOLDER,
                Type::Body,
                c.accent,
            )));
        }
        if !container || n > 1 {
            line = line.child(slot(kit::secondary_text(count)));
        }
    }
    let label = kit::text::one_line(
        if container { Type::Name } else { Type::Body },
        c.text,
        name,
    );
    line = line.child(kit::v_flex().w(px(320.0)).min_w_0().child(label));
    if !detail.is_empty() && (wide || quantity.is_some() || held == 0) {
        line = line.child(
            kit::text::one_line(Type::Small, c.muted, detail)
                .w(if wide { px(168.0) } else { px(104.0) })
                .flex_none(),
        );
    }
    line = line.child(div().flex_1().min_w_0());
    if quantity.is_none() {
        line = line.child(
            kit::h_flex()
                .w(px(80.0))
                .justify_end()
                .flex_none()
                .child(kit::secondary_text(holding)),
        );
    }
    let show = active || action == "Details";
    line = line.child(
        kit::h_flex().w(px(56.0)).justify_end().flex_none().child(
            kit::text(
                Type::Small,
                if show {
                    c.muted
                } else {
                    gpui::transparent_black()
                },
                action,
            )
            .group_hover(group.clone(), |s| s.text_color(c.accent))
            .flex_none(),
        ),
    );
    let area = div().group(group).child(line);
    if container {
        band(area)
    } else {
        area.into_any_element()
    }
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
        "Item details"
    } else if adding {
        "Add to party inventory?"
    } else {
        "Remove from party inventory?"
    };
    let mut dialog = kit::Dialog::new("inventory-question", title)
        .on_escape(move |window, cx| escape(&(), window, cx))
        .action(
            Button::secondary("inventory-cancel", if details { "Close" } else { "Cancel" })
                .on_click(cx.listener(move |root, _, window, cx| cancel(root, window, cx))),
        )
        .child(kit::text(
            Type::Heading,
            colors().text,
            change.name().to_owned(),
        ));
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
                .child(kit::body_text(label))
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
