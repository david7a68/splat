//! The party tile: one item for each player, with the party bar's parts (`party::bar::parts`)
//! and its order of what gives way (`party_bar::steps`). In a tile at least as wide as it is
//! tall each item is a row of one `Scan` height on one line; in a taller tile an item wraps:
//! portrait and name, then HP, then the stats, with `M` between items. Up and Down move between
//! players; Enter or a press opens the sheet on Party. The source status stands at the title
//! line's end, in its short form when the full one does not fit.
use super::super::tile::{Body, Room, View};
use crate::gui::pages::party::bar;
use crate::gui::theme::{Density, M, S, Type, XS};
use crate::gui::{SplatRoot, kit, theme};
use crate::screen::Tile;
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div,
};
use splat_party::party_bar::{self, Measured, Step};

/// The tile.
pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let app = &root.app;
    let run = app
        .encounters
        .run()
        .map(crate::encounter_run::Run::party_now)
        .unwrap_or_default();
    let glances = app.party.glances(&run);
    let source = app.party.glance_source(!run.is_empty());
    let actions = source_status(&source, room.actions, window);
    if glances.is_empty() {
        let open = kit::Link::new(id(room, "open-party"), "Open Party")
            .on_click(cx.listener(|root, _, _, cx| root.show_page(crate::Page::Party, cx)));
        return View {
            actions,
            body: Body::Empty {
                words: "No players in this campaign’s party yet.".into(),
                action: Some(open.into_any_element()),
            },
            footer: Vec::new(),
        };
    }
    let selected = {
        let state = root.pages.screen.tile(&room.id, cx);
        state.selected = state.selected.min(glances.len() - 1);
        state.selected
    };
    let measured: Vec<Measured> = glances.iter().map(|g| bar::measure(window, g)).collect();
    // A row's sides (`kit::Row`'s `S`) hold the measure's own `XS` at each end.
    let room_width = f32::from(room.content_width() - S * 2.0 + XS * 2.0);
    let wide = room.width >= room.height;
    let step = if wide {
        fit(&measured, |item, step| item.width(step) <= room_width)
    } else {
        fit(&measured, |item, step| {
            wrapped_width(item, step) <= room_width
        })
    };
    let mut items = div()
        .flex()
        .flex_col()
        .w_full()
        .when(!wide, |items| items.gap(M));
    for (at, glance) in glances.iter().enumerate() {
        let parts = bar::parts(glance, step, &source.word, window);
        let label = parts.label.clone();
        let hover = parts.hover.clone();
        let content: AnyElement = if wide {
            div()
                .flex()
                .flex_row()
                .items_center()
                .overflow_hidden()
                .children(bar::line(parts))
                .into_any_element()
        } else {
            wrapped(parts)
        };
        let member = glance.id.clone();
        let mut row = kit::list::Row::new(
            ElementId::Name(format!("screen-party-{}-{at}", room.id.0).into()),
            label,
        )
        .selected(room.focused && at == selected)
        .on_click(cx.listener(move |root, _, _, cx| open_sheet(root, member.clone(), cx)))
        .child(content);
        row = if wide {
            row.height(Density::Scan.row())
        } else {
            row.height(Density::Scan.row()).grows()
        };
        items = items.child(
            div()
                .id(ElementId::Name(
                    format!("screen-party-hover-{}-{at}", room.id.0).into(),
                ))
                .child(row)
                .tooltip(kit::tooltip::tip(hover.into())),
        );
    }
    View {
        actions,
        body: Body::Content(items.into_any_element()),
        footer: Vec::new(),
    }
}

/// The first step, from the fullest down, at which every item `fits`; else the last.
fn fit(items: &[Measured], fits: impl Fn(&Measured, Step) -> bool) -> Step {
    let most = items.iter().map(|item| item.stats.len()).max().unwrap_or(0);
    let steps = party_bar::steps(most);
    steps
        .iter()
        .copied()
        .find(|step| items.iter().all(|item| fits(item, *step)))
        .or_else(|| steps.last().copied())
        .expect("at least one step")
}

/// A wrapped item's widest line: portrait and name; HP, temporary HP and its state; its stats.
fn wrapped_width(item: &Measured, step: Step) -> f32 {
    let one = Measured {
        stats: Vec::new(),
        hp: 0.0,
        temp: None,
        full_word: None,
        icon_word: None,
        ..item.clone()
    };
    let two = Measured {
        first: None,
        initial: None,
        stats: Vec::new(),
        ..item.clone()
    };
    let three = Measured {
        first: None,
        initial: None,
        hp: 0.0,
        temp: None,
        full_word: None,
        icon_word: None,
        ..item.clone()
    };
    let no_portrait = Step {
        portrait: false,
        ..step
    };
    [
        one.width(step),
        two.width(no_portrait),
        three.width(no_portrait),
    ]
    .into_iter()
    .fold(0.0, f32::max)
}

/// An item in three lines.
fn wrapped(parts: bar::Parts) -> AnyElement {
    let line = || div().flex().flex_row().items_center().flex_wrap();
    let mut first = line();
    if let Some(portrait) = parts.portrait {
        first = first.child(div().mr(XS).child(portrait));
    }
    if let Some(name) = parts.name {
        first = first.child(name);
    }
    let mut second = line().child(parts.hp);
    if let Some(temp) = parts.temp {
        second = second.child(div().ml(XS).child(temp));
    }
    if let Some(state) = parts.state {
        second = second.child(div().ml(S).child(state));
    }
    let third = line().gap(S).children(parts.stats);
    div()
        .flex()
        .flex_col()
        .py(XS)
        .gap(XS)
        .child(first)
        .child(second)
        .child(third)
        .into_any_element()
}

/// The source status in the room the title line leaves: its full words, else its short form,
/// else nothing. Hover keeps the full words.
fn source_status(source: &party_bar::Source, room: Pixels, window: &mut Window) -> Vec<AnyElement> {
    let width = |words: &str| {
        kit::measure::icon_width(window, Type::Small, source.icon)
            + XS
            + kit::measure::width(window, Type::Small, words)
    };
    let Some(words) = [source.word.as_str(), source.short]
        .into_iter()
        .find(|words| width(words) <= room)
        .map(str::to_owned)
    else {
        return Vec::new();
    };
    let status = div()
        .id("screen-party-source")
        .child(kit::status(&kit::Status::new(
            source.icon,
            words.clone(),
            theme::color(source.color),
        )))
        .with_tooltip(source.word.clone());
    vec![kit::target(status, words).into_any_element()]
}

/// The player's sheet, on Party.
fn open_sheet(root: &mut SplatRoot, member: String, cx: &mut Context<SplatRoot>) {
    root.app.party.choose(member);
    root.show_page(crate::Page::Party, cx);
}

/// Up and Down move between players; Enter on the tile opens the chosen player's sheet.
pub(super) fn key(
    root: &mut SplatRoot,
    tile: &Tile,
    key: &str,
    own: bool,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let count = root.app.party.reader.members.len();
    if count == 0 {
        return false;
    }
    let state = root.pages.screen.tile(&tile.id, cx);
    match key {
        "up" => state.selected = state.selected.saturating_sub(1),
        "down" => state.selected = (state.selected + 1).min(count - 1),
        "enter" if own => {
            let at = state.selected.min(count - 1);
            let member = root.app.party.reader.members[at].id.clone();
            open_sheet(root, member, cx);
        }
        _ => return false,
    }
    true
}

fn id(room: &Room, part: &str) -> ElementId {
    ElementId::Name(format!("screen-{}-{}", room.id.0, part).into())
}

use gpui::prelude::*;
use kit::WithTooltip as _;
