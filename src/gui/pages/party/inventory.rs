//! Shared equipment uses the sheet's space. Choosing a row only opens a question.
use super::{Button, SplatRoot, icons, kit};
use crate::gui::theme::{Density, LIST_MEASURE, M, S, Type, colors};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div,
    prelude::*, px,
};
use splat_party::inventory::{Change, Pane};

pub(super) fn open(root: &mut SplatRoot) {
    root.app.party.by_hand.leave();
    if root.app.party.by_hand.form.is_some() {
        return;
    }
    root.pages.party.inventory.reset();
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
    let wide = width >= px(590.0);
    let blocked = root.app.party.reader.inventory_blocked();
    let title = if adding {
        "Add to party inventory"
    } else {
        "Party inventory"
    };
    let heading = kit::heading(kit::Heading::Name(title), true);
    let header = if adding {
        kit::v_flex()
            .child(
                Button::quiet("inventory-back", "Back to inventory")
                    .icon(icons::HISTORY_BACK)
                    .line_start()
                    .on_click(kit::clicked(cx, open)),
            )
            .child(heading)
    } else {
        kit::wrapping_row()
            .gap(M)
            .justify_between()
            .child(heading)
            .child(
                Button::secondary("inventory-add", "Add item")
                    .icon(icons::ADD)
                    .blocked(blocked)
                    .on_click(kit::clicked(cx, |root| {
                        if let Some(session) = root.app.settings.campaign_session().1 {
                            root.app.party.reader.open_catalog(session, &root.ctx);
                            root.pages.party.inventory.reset();
                            root.pages.party.focus_inventory = true;
                        }
                    })),
            )
    };
    let mut pane = kit::v_flex()
        .size_full()
        .max_w(LIST_MEASURE + px(310.0))
        .gap(S)
        .child(header);
    if let Some(status) = inv.progress().or(blocked.filter(|_| inv.error.is_none())) {
        pane = pane.child(kit::secondary_text(status));
    }
    let keys = kit::Keys::new(
        count,
        8,
        |root: &mut SplatRoot| &mut root.pages.party.inventory,
        |root, at, _, cx| {
            let reader = &mut root.app.party.reader;
            if reader.inventory_blocked().is_none()
                && let Some(choice) = reader.inventory.row(at)
            {
                reader.inventory.confirm(choice);
                cx.notify();
            }
        },
    );
    if adding || inv.count().is_some_and(|n| n > 8) || !inv.query().is_empty() {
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
                root.pages.party.inventory.reset();
            },
        )
        .focus_selected(std::mem::take(&mut root.pages.party.focus_inventory));
        pane = pane.child(keys.field(field, cx));
    }
    if let Pane::Confirm(change) = inv.pane() {
        pane = pane.child(question(change, blocked, window, cx));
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
                    .filter_map(|at| {
                        let choice = root.app.party.reader.inventory.row(at)?;
                        Some(row(choice, wide, &list_keys, at, cx))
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

fn row(
    choice: Change,
    wide: bool,
    keys: &kit::Keys<SplatRoot>,
    at: usize,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let name = choice.name().to_owned();
    let (id, quantity, detail, action) = match choice {
        Change::Add(d, _) => (
            format!("definition-{}-{}", d.kind, d.id),
            None,
            d.detail,
            "Add…",
        ),
        Change::Remove(item, _) => {
            let detail = if let Some(reason) = item.blocked.as_ref() {
                reason.clone()
            } else if !item.detail.is_empty() {
                item.detail
            } else if item.location != "Party inventory" {
                format!("In {}", item.location)
            } else {
                item.definition.map(|d| d.detail).unwrap_or_default()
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
    let count = quantity.map_or_else(String::new, |q| format!("{q} × "));
    let words = format!("{count}{name} · {detail} · {action}");
    let keys = keys.clone();
    let mut line = kit::Row::new(ElementId::Name(format!("inventory-row-{id}").into()), words)
        .listed(keys.listed())
        .height(if wide { Density::Read.row() } else { px(52.0) })
        .on_click(cx.listener(move |root, _, window, cx| keys.act(root, at, window, cx)));
    if quantity.is_some() {
        line = line.child(
            kit::h_flex()
                .flex_none()
                .min_w(px(32.0))
                .child(kit::body_text(count)),
        );
    }
    let label = kit::text::one_line(Type::Body, c.text, name);
    let detail = kit::text::one_line(Type::Small, c.muted, detail);
    let column = || kit::v_flex().flex_1().min_w_0();
    if wide {
        line = line
            .child(column().max_w(px(320.0)).child(label))
            .child(column().child(detail));
    } else {
        line = line.child(column().child(label).child(detail));
    }
    line.child(
        kit::text(
            Type::Small,
            if quantity.is_some() {
                c.muted
            } else {
                c.accent
            },
            action,
        )
        .flex_none(),
    )
    .into_any_element()
}

fn question(
    change: &Change,
    blocked: Option<&'static str>,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> kit::Dialog {
    let cancel = |root: &mut SplatRoot| root.app.party.reader.inventory.cancel();
    let escape = kit::on_edit(cx, move |root, _: &()| cancel(root));
    let send = kit::clicked(cx, |root| {
        if let Some(session) = root.app.settings.campaign_session().1 {
            root.pages.party.focus_inventory = root.app.party.reader.inventory.adding();
            root.app.party.reader.send_inventory(session, &root.ctx);
        }
    });
    let adding = matches!(change, Change::Add(..));
    let title = if adding {
        "Add to party inventory?"
    } else {
        "Remove from party inventory?"
    };
    let mut dialog = kit::Dialog::new("inventory-question", title)
        .on_escape(move |window, cx| escape(&(), window, cx))
        .action(Button::secondary("inventory-cancel", "Cancel").on_click(kit::clicked(cx, cancel)))
        .child(kit::text(
            Type::Heading,
            colors().text,
            change.name().to_owned(),
        ));
    if let Change::Remove(item, _) = change {
        dialog = dialog.child(kit::secondary_text(format!(
            "{} · {} in this stack",
            item.location, item.quantity
        )));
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
    if let Change::Add(d, _) = change {
        dialog = dialog.child(kit::secondary_text(d.detail.clone()));
    }
    let whole = matches!(change, Change::Remove(item, _) if item.whole_only());
    let bundles = matches!(change, Change::Add(d, _) if d.bundle > 1);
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
                format!("Remove {} of {}", change.quantity(), change.limit()),
            )
            .blocked(blocked)
            .on_click(send),
        )
    }
}
