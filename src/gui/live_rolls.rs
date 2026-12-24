//! The recent D&D Beyond rolls: the layer, the latest roll, and the DM screen's tile.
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

pub(super) fn toggle(
    root: &mut SplatRoot,
    rail: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if open(window, cx) {
        kit::menu::close_open_popup(window, cx);
    } else if !root.modal_open(window, cx) {
        root.pages.rolls.rail = rail;
        kit::menu::open_for_reading(id(), window, cx);
    }
    cx.notify();
}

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

/// The latest roll shows its total and the start of a name in this room.
pub(crate) const LEAST: gpui::Pixels = px(120.0);
/// With less room than this after the total, the name has no letters.
const NAME_START: gpui::Pixels = px(36.0);

pub(crate) fn space(reader: &Reader, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let width = if reader.signed_in() { LEAST } else { px(0.0) };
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

pub(crate) fn latest(reader: &Reader, cx: &mut Context<SplatRoot>) -> Option<kit::Button> {
    let entry = reader.rolls.entries().front()?;
    let private = matches!(&entry.report, Report::Roll(roll) if roll.private);
    let button = latest_button(reader, summary(entry), private, cx).fit();
    Some(button.when(!private, |button| button.icon(icons::DICE)))
}

fn latest_button(
    reader: &Reader,
    label: String,
    private: bool,
    cx: &mut Context<SplatRoot>,
) -> kit::Button {
    kit::Button::quiet("latest-beyond-roll", label)
        .name(format!(
            "{}Show recent D&D Beyond rolls",
            if private { "Private roll. " } else { "" }
        ))
        .hint(hint(reader))
        .density(Density::Scan)
        .on_click(cx.listener(|root, _, window, cx| toggle(root, false, window, cx)))
}

/// The room that the total alone needs. It is the same for each total of up to three digits, so that
/// the next roll moves nothing.
pub(crate) fn total_width(reader: &Reader, window: &Window) -> Option<gpui::Pixels> {
    let Report::Roll(roll) = &reader.rolls.entries().front()?.report else {
        return None;
    };
    let width = |label: String| {
        let button = kit::Button::quiet("latest-beyond-roll", label);
        button.density(Density::Read).flush().width(window).ceil()
    };
    Some(width("000".into()).max(width(roll.total.to_string())))
}

/// The latest roll in this room of the fight's line, as high as that line: its words, else its total
/// alone, which is never cut. The rail says that the rolls are offline, so such a report shows only
/// when it fits.
pub(crate) fn latest_in(
    reader: &Reader,
    room: gpui::Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::Button> {
    let whole = latest(reader, cx)?.density(Density::Read);
    if whole.width(window) <= room {
        return Some(whole);
    }
    let Report::Roll(roll) = &reader.rolls.entries().front()?.report else {
        return None;
    };
    let mut button = |label| latest_button(reader, label, roll.private, cx).density(Density::Read);
    let total = match roll.private {
        true => button(format!("Private · {}", roll.total)),
        false => button(roll.total.to_string()).icon(icons::DICE),
    };
    let marked = total.width(window);
    Some(if marked + NAME_START <= room {
        whole
    } else if marked <= room {
        total
    } else {
        button(roll.total.to_string()).flush()
    })
}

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
    let detail = Some(&roll.detail).filter(|detail| !detail.is_empty());
    let info = kit::v_flex()
        .flex_1()
        .min_w_0()
        .child(kit::flex_row().gap(S).child(labels).child(time()))
        .children(detail.map(|detail| kit::secondary_text(detail.clone())));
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

/// The newest first. The rows stay put until the DM scrolls to the top. `None` shows a preview
/// that marks nothing read.
pub(crate) fn history(
    reader: &Reader,
    connected: bool,
    reading: Option<(&mut Reading, bool)>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut list = kit::v_flex().min_w_0().w_full();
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
