//! One read-only list for the DM screen and the on-demand recent rolls layer.
//! Receiving a message never opens the layer or changes a selection in the fight.
use super::theme::{Density, S, Type, XS, colors};
use super::{SplatRoot, icons, kit};
use gpui::{AnyElement, Context, ElementId, IntoElement, ParentElement, Styled, Window, div, px};
use splat_party::party_sync::{
    Reader,
    live_rolls::{Reading, Report},
};

fn id() -> ElementId {
    ElementId::Name("beyond-rolls".into())
}

pub(super) fn toggle(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if kit::menu::is_open(&id(), window, cx) {
        kit::menu::close_open_popup(window, cx);
    } else if !root.modal_open(window, cx) {
        kit::menu::open_for_reading(id(), window, cx);
    }
    cx.notify();
}

/// An explicitly opened history shares the Keys panel's reading, scroll and return-focus rules.
pub(super) fn layer(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    if !kit::menu::is_open(&id(), window, cx) {
        root.pages.rolls = Reading::default();
        return None;
    }
    let left = root.rail_width(window, cx);
    let at_top =
        kit::menu::layer_scroll(window, cx).is_none_or(|scroll| scroll.offset().y >= px(0.0));
    let panel = kit::target(
        kit::v_flex()
            .gap(S)
            .p(XS)
            .w(px(480.0))
            .child(kit::text(Type::Heading, colors().text, "D&D Beyond rolls"))
            .child(history(
                &root.app.party.reader,
                &mut root.pages.rolls,
                at_top,
                false,
                cx,
            )),
        "Recent D&D Beyond rolls",
    );
    Some(
        div()
            .absolute()
            .left(left)
            .top(S * 2.0)
            .w(px(0.0))
            .child(kit::menu::layer_for(&id(), panel, window, cx))
            .into_any_element(),
    )
}

/// Leave room for a die, the total and a short name even before the first roll.
/// Otherwise a roll on a narrow screen could displace the names in the turn strip.
pub(crate) fn space(reader: &Reader, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let width = if reader.signed_in() {
        px(120.0)
    } else {
        px(0.0)
    };
    kit::h_flex()
        .flex_1()
        .min_w(width)
        .justify_end()
        .children(latest(reader, cx))
}

/// A single line inside an existing band. The total leads so a long label gives way first.
pub(crate) fn latest(reader: &Reader, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let entry = reader.rolls.entries().front()?;
    let label = match &entry.report {
        Report::Roll(roll) => format!("{}   {} · {}", roll.total, roll.who, roll.label),
        Report::Lost => "Rolls offline".into(),
        Report::Reconnected => "Rolls reconnected".into(),
    };
    let hint = format!(
        "{} · {label}\nShow recent D&D Beyond rolls (Alt+R)",
        entry.time
    );
    Some(
        kit::Button::quiet("latest-beyond-roll", label)
            .name("Show recent D&D Beyond rolls")
            .hint(hint)
            .density(Density::Scan)
            .icon(icons::DICE)
            .fit()
            .on_click(cx.listener(|root, _, window, cx| toggle(root, window, cx)))
            .into_any_element(),
    )
}

/// The tile and the layer both show receipt order. An older page of results stays put
/// until the DM scrolls to the top. A new message takes no keyboard or pointer action.
pub(crate) fn history(
    reader: &Reader,
    reading: &mut Reading,
    at_top: bool,
    narrow: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let mut list = kit::v_flex().min_w_0().w_full();
    let entries = reading.rows(&reader.rolls, at_top);
    if entries.is_empty() {
        let words = if reader.stream_open() {
            "Waiting for rolls from D&D Beyond."
        } else if reader.local_scope().is_none() {
            "Link this campaign to D&D Beyond to see rolls."
        } else if reader.signed_in() {
            "Connecting to D&D Beyond…"
        } else {
            "Connect to D&D Beyond in Settings to see rolls."
        };
        return kit::secondary_text(words).into_any_element();
    }
    for (i, entry) in entries.iter().enumerate() {
        let mut row = kit::h_flex()
            .w_full()
            .gap(S)
            .py(XS)
            .child(kit::text(Type::Small, c.muted, entry.time.clone()).flex_none());
        match &entry.report {
            Report::Lost => {
                row = row.child(
                    kit::text(Type::Body, c.result.error, "Connection lost")
                        .min_w_0()
                        .flex_1(),
                )
            }
            Report::Reconnected => {
                row = row.child(
                    kit::secondary_text("Reconnected. Some rolls may be missing.")
                        .min_w_0()
                        .flex_1(),
                )
            }
            Report::Roll(roll) => {
                let name = kit::text(Type::Strong, c.text, roll.who.clone());
                let kind = kit::text(Type::Body, c.text, roll.label.clone());
                let labels = if narrow {
                    kit::v_flex().min_w_0().child(name).child(kind)
                } else {
                    kit::wrapping_row().gap_x(S).child(name).child(kind)
                };
                let mut info = kit::v_flex().flex_1().min_w_0().child(labels);
                if !roll.detail.is_empty() {
                    info = info.child(kit::secondary_text(roll.detail.clone()));
                }
                row = row
                    .child(info)
                    .child(kit::text(Type::Numeral, c.text, roll.total.to_string()).flex_none());
            }
        }
        if i == 0 && at_top && reader.rolls.unread() != 0 {
            let shown = reader.rolls.revision();
            let root = cx.weak_entity();
            row = row
                .relative()
                .child(kit::on_paint(move |bounds, window, cx| {
                    if window.content_mask().bounds.contains(&bounds.center()) {
                        window.defer(cx, move |_, cx| {
                            let _ = root.update(cx, |root, cx| {
                                if root.app.party.reader.rolls.read(shown) {
                                    cx.notify();
                                }
                            });
                        });
                    }
                }));
        }
        list = list.child(row).child(kit::rule());
    }
    list.into_any_element()
}
