//! One read-only list for the DM screen and the on-demand recent rolls layer.
//! Receiving a message never opens the layer or changes a selection in the fight.
use super::theme::{Density, S, Type, XS, colors};
use super::{SplatRoot, icons, kit};
use gpui::prelude::FluentBuilder as _;
use gpui::{AnyElement, Context, ElementId, IntoElement, ParentElement, Styled, Window, div, px};
use splat_party::party_sync::{
    Reader,
    live_rolls::{Entry, Reading, Report},
};

fn id() -> ElementId {
    ElementId::Name("beyond-rolls".into())
}

pub(super) fn open(window: &Window, cx: &gpui::App) -> bool {
    kit::menu::is_open(&id(), window, cx)
}

#[derive(Default)]
pub(crate) struct History {
    reading: Reading,
    rail: bool,
}

pub(super) fn toggle_rail(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    toggle_from(root, true, window, cx);
}

pub(super) fn toggle(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    toggle_from(root, false, window, cx);
}

fn toggle_from(root: &mut SplatRoot, rail: bool, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if open(window, cx) {
        kit::menu::close_open_popup(window, cx);
    } else if !root.modal_open(window, cx) {
        root.pages.rolls.rail = rail;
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
    if !open(window, cx) {
        root.pages.rolls = History::default();
        return None;
    }
    let origin = div().absolute().w(px(0.0));
    let origin = if root.pages.rolls.rail {
        origin.left(root.rail_width(window, cx)).bottom(S * 2.0)
    } else if root.app.page == crate::Page::Screen && !root.app.encounters.has_run() {
        // Without a fight the latest roll is beside Arrange in the bottom band.
        origin.right(S).bottom(Density::Read.row())
    } else {
        origin
            .right(S)
            .top(super::pages::run::strip_height(root).unwrap_or(Density::Glance.control()) + S)
    };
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
                root.app.settings.account() == crate::settings::Account::Connected,
                Some((&mut root.pages.rolls.reading, at_top)),
                cx,
            )),
        "Recent D&D Beyond rolls",
    );
    Some(
        origin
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

fn minute(entry: &Entry) -> &str {
    entry.time.get(..5).unwrap_or(&entry.time)
}

fn summary(entry: &Entry) -> String {
    match &entry.report {
        Report::Roll(roll) => {
            let prefix = if roll.private { "Private · " } else { "" };
            format!("{prefix}{}   {} · {}", roll.total, roll.who, roll.label)
        }
        Report::Lost => "Rolls offline".into(),
        Report::Reconnected => "Rolls reconnected".into(),
    }
}

/// The rail and the latest result both disclose the entire report on hover.
pub(super) fn hint(reader: &Reader) -> String {
    let action = "Show recent D&D Beyond rolls (Alt+R)";
    let Some(entry) = reader.rolls.entries().front() else {
        return action.into();
    };
    let mut text = format!("{} · {}", minute(entry), summary(entry));
    if let Report::Roll(roll) = &entry.report
        && !roll.detail.is_empty()
    {
        text.push('\n');
        text.push_str(&roll.detail);
    }
    format!("{text}\n{action}")
}

/// Privacy and total lead so a long label gives way first.
pub(crate) fn latest(reader: &Reader, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let entry = reader.rolls.entries().front()?;
    let label = summary(entry);
    let private = matches!(&entry.report, Report::Roll(roll) if roll.private);
    Some(
        kit::Button::quiet("latest-beyond-roll", label)
            .name(if private {
                "Private roll. Show recent D&D Beyond rolls"
            } else {
                "Show recent D&D Beyond rolls"
            })
            .hint(hint(reader))
            .density(Density::Scan)
            .when(!private, |button| button.icon(icons::DICE))
            .fit()
            .on_click(cx.listener(|root, _, window, cx| toggle(root, window, cx)))
            .into_any_element(),
    )
}

/// Keep totals in a column beside the names, even across a wide tile.
fn report_row(entry: &Entry, newest: bool) -> gpui::Div {
    let c = colors();
    let row = || kit::flex_row().w_full().gap(S).py(XS).pr(XS);
    let time = || kit::secondary_text(minute(entry).to_owned()).flex_none();
    let notice = |words: gpui::Div| row().child(words.min_w_0().flex_1()).child(time());
    let roll = match &entry.report {
        Report::Lost => return notice(kit::text(Type::Body, c.result.error, "Connection lost")),
        Report::Reconnected => {
            return notice(kit::secondary_text(
                "Reconnected. Some rolls may be missing.",
            ));
        }
        Report::Roll(roll) => roll,
    };
    let total = kit::text(
        Type::NumeralLarge,
        if newest { c.accent } else { c.text },
        roll.total.to_string(),
    )
    .min_w(super::theme::MIN_TARGET)
    .flex_none()
    .text_right();
    let labels = kit::wrapping_row()
        .gap_x(S)
        .flex_1()
        .min_w_0()
        .child(kit::text(Type::Name, c.text, roll.who.clone()).min_w_0())
        .child(kit::body_text(roll.label.clone()).min_w_0());
    let mut info = kit::v_flex()
        .flex_1()
        .min_w_0()
        .child(kit::flex_row().gap(S).child(labels).child(time()));
    if !roll.detail.is_empty() {
        info = info.child(kit::secondary_text(roll.detail.clone()));
    }
    row().child(total).child(info)
}

pub(crate) fn empty(reader: &Reader, connected: bool) -> (&'static str, Option<crate::Page>) {
    if reader.stream_open() {
        ("Waiting for rolls from D&D Beyond.", None)
    } else if !connected {
        (
            "Connect to D&D Beyond to see rolls.",
            Some(crate::Page::Settings),
        )
    } else if reader.local_scope().is_none() {
        (
            "Link this campaign to D&D Beyond to see rolls.",
            Some(crate::Page::Campaign),
        )
    } else {
        ("Connecting to D&D Beyond…", None)
    }
}

/// The tile and the layer both show receipt order. An older page of results stays put
/// until the DM scrolls to the top. A new message takes no keyboard or pointer action.
pub(crate) fn history(
    reader: &Reader,
    connected: bool,
    reading: Option<(&mut Reading, bool)>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut list = kit::v_flex().min_w_0().w_full();
    // Arrange previews the latest rows without moving the reader or marking a roll read.
    let (entries, at_top) = match reading {
        Some((reading, top)) => (reading.rows(&reader.rolls, top), top),
        None => (reader.rolls.entries(), false),
    };
    if entries.is_empty() {
        return kit::body_text(empty(reader, connected).0).into_any_element();
    }
    for (i, entry) in entries.iter().enumerate() {
        let mut row = report_row(entry, i == 0 && at_top);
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
