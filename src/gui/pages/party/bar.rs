//! The party at a glance, below the Session page while a session is played. Each member is a portrait, a first name, HP with its
//! bar and a few numbers; a press opens the sheet. When the line is short of room, the optional
//! numbers go first, then the portraits, then the names shorten to distinct prefixes; no item is cut,
//! and `N more` names the rest.
use crate::design::memo::{Memo, Revision};
use crate::gui::kit::{self, IconButton, WithTooltip as _};
use crate::gui::theme::{Density, L, M, S, Type, TypeExt, XS, colors};
use crate::gui::{SplatRoot, icons, theme};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    Window, div, prelude::*, px,
};
use splat_party::party_bar::{self, Glance, Measured, Names, Step, known};

const PORTRAIT: Pixels = px(24.0);

pub(super) type Glances =
    Memo<(Revision, Revision, Revision, Revision), std::sync::Arc<Vec<Glance>>>;

/// The maximum's slot in the HP readout: three digits at least, or the `/max` words when they are
/// wider.
fn max_slot(window: &Window, glance: &Glance) -> Pixels {
    let max = known(glance.max_hp);
    kit::measure::width(window, Type::Small, &"0".repeat(3.max(max.len()))).max(
        kit::measure::width(
            window,
            Type::Small,
            &splat_party::combat_sync::fraction("", &max),
        ),
    )
}

/// Measure current HP in the same type as `kit::hp::readout_in_slot`, then add the maximum's slot.
fn hp_width(window: &Window, glance: &Glance) -> Pixels {
    kit::measure::width(
        window,
        kit::hp::current_type(glance.hp, glance.max_hp),
        &known(glance.hp),
    ) + max_slot(window, glance)
}

/// A stat as it reads: its label, a space, its value.
fn stat_words(label: &str, value: Option<i64>) -> String {
    format!("{label} {}", known(value))
}

/// One member's parts, measured in the bar's type (`party_bar::Item::measure`).
pub(crate) fn measure(window: &Window, glance: &Glance) -> Measured {
    let small = |words: &str| f32::from(kit::measure::width(window, Type::Small, words));
    let first = glance.first_name.as_str();
    let state = kit::hp::word(glance.hp, glance.max_hp);
    let icon = |glyph: &str| f32::from(kit::measure::icon_width(window, Type::Small, glyph));
    Measured {
        first: (!first.is_empty()).then(|| small(first)),
        initial: (!first.is_empty()).then(|| small(&glance.short_name)),
        hp: f32::from(hp_width(window, glance)),
        temp: (glance.temp > 0)
            .then(|| icon(icons::TEMP_HP) + f32::from(XS) + small(&format!("+{}", glance.temp))),
        full_word: state.map(|(glyph, word, _)| icon(glyph) + f32::from(XS) + small(word)),
        icon_word: state.map(|(glyph, _, _)| icon(glyph)),
        stats: glance
            .stats()
            .into_iter()
            .map(|(label, value)| small(&stat_words(label, value)))
            .collect(),
    }
}

/// The bar: each member measured by GPUI's text layout and fitted (`party_bar::fit`). While a fight is open, the bar holds its level and its item widths until
/// the fight ends, so nothing moves back as HP changes.
pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let app = &root.app;
    let state = &mut root.pages.party;
    state.fight.set(super::open_fight(app));
    let (sheets, tonight, by_hand) = app.party.glance_revisions();
    let key = (sheets, tonight, by_hand, state.fight.revision());
    let glances = state
        .bar
        .get_or(key, || app.party.glances(&state.fight).into())
        .clone();
    let source = app.party.glance_source(&glances);
    // While a fight is open, the bar holds its level until the fight ends.
    let fight = app
        .encounters
        .run()
        .filter(|run| !run.ended())
        .map(crate::encounter_run::Run::id);
    let inert = app.window_dialog_open();
    let bar_width = window.viewport_size().width - root.rail_width(window, cx) - M * 2.0;
    let room = bar_width
        - kit::measure::width(window, Type::Label, "PARTY")
        - L
        - Density::Read.control()
        - S;
    let gap = M;
    let more_width =
        |hidden: usize| kit::measure::width(window, Type::Small, &format!("{hidden} more"));
    let measured: Vec<Measured> = glances.iter().map(|g| measure(window, g)).collect();
    let fitted = party_bar::fit(
        &measured,
        party_bar::Room {
            room: f32::from(room),
            gap: f32::from(gap),
            bar_width: f32::from(bar_width),
            fight,
            party: glances.iter().map(|glance| glance.id.clone()).collect(),
        },
        |hidden| f32::from(more_width(hidden)),
        root.pages.party.bar_hold.as_ref(),
    );
    root.pages.party.bar_hold = fitted.hold.clone();
    let (step, kept) = (fitted.step, fitted.kept);
    // The source is measured by itself, after the items are fitted: it shows whenever the room
    // they leave holds it, in full or else in its short form. It never takes room from an item.
    let hidden_count = glances.len() - kept;
    let used = px(fitted.widths[..kept].iter().sum::<f32>())
        + gap * kept.saturating_sub(1) as f32
        + if hidden_count == 0 {
            px(0.0)
        } else {
            gap + more_width(hidden_count) + XS * 2.0
        };
    let free = room - used - L;
    let source_width = |words: &str| {
        kit::measure::icon_width(window, Type::Small, source.icon)
            + XS
            + kit::measure::width(window, Type::Small, words)
    };
    let shown_source = [source.word.as_str(), source.short]
        .into_iter()
        .find(|words| source_width(words) <= free)
        .map(str::to_owned);
    // The items' line is the room they were fitted to, less the source beside the close button,
    // so a fitted item is never clipped by a label or button drawn a pixel wider than measured.
    let line_width = room
        - shown_source
            .as_deref()
            .map_or(px(0.0), |words| source_width(words) + S);
    let mut items = kit::h_flex()
        .gap(gap)
        .flex_none()
        .w(line_width)
        .overflow_hidden();
    let hovered = root.pages.party.hovered_bar.as_ref();
    for (glance, width) in glances.iter().zip(&fitted.widths).take(kept) {
        items = items.child(item(
            glance,
            step,
            px(*width),
            &app.party,
            hovered,
            window,
            cx,
        ));
    }
    let hidden: Vec<&Glance> = glances.iter().skip(kept).collect();
    if !hidden.is_empty() {
        let lines: Vec<String> = hidden
            .iter()
            .map(|glance| format!("{} · {}", glance.name, glance.facts()[0]))
            .collect();
        let words = lines.join("; ");
        // Focus or hover previews the names. A press opens the same list as a menu.
        let count = format!("{} more", hidden.len());
        let focus = root
            .pages
            .party
            .more_focus
            .get_or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        let more = div()
            .id("party-bar-more")
            .flex()
            .items_center()
            .flex_none()
            .h(Density::Read.row())
            // The ring is inside the measured `XS` sides, so the fit's width holds.
            .px(XS - theme::FOCUS_WIDTH)
            .rounded(theme::RADIUS_CONTROL)
            .border(theme::FOCUS_WIDTH)
            .border_color(gpui::transparent_black())
            .cursor_pointer()
            .hover(|row| row.bg(c.hover))
            .child(kit::secondary_text(count.clone()));
        let menu_id = ElementId::from("party-bar-members");
        let opener = menu_id.clone();
        let more = preview(
            more,
            ("party-bar-more".into(), &focus),
            (lines.join("\n"), "party-bar-more-list".into()),
            hovered,
            window,
            cx,
        )
        .on_click(move |_, window, cx| kit::menu::open_popup(opener.clone(), window, cx));
        let more = kit::named_target(more, gpui::Role::Button, format!("{count}: {words}"));
        let stack = kit::v_flex().flex_none().child(kit::target(more, count));
        if kit::menu::is_open(&menu_id, window, cx) {
            let mut menu = kit::LayerMenu::new(menu_id);
            for member in hidden {
                let id = member.id.clone();
                menu = menu.item(
                    kit::MenuItem::keyed(id.clone(), member.name.clone())
                        .detail(member.facts()[0].clone())
                        .on_click(cx.listener(move |root, _, _, cx| {
                            super::open_member(root, id.clone(), cx);
                        })),
                );
            }
            items = items.child(menu.on_trigger(stack));
        } else {
            items = items.child(stack);
        }
    }
    let source_status = shown_source.map(|words| {
        let status = div()
            .id("party-bar-source")
            .child(kit::status(&kit::Status::new(
                source.icon,
                words.clone(),
                theme::color(source.color),
            )))
            .with_tooltip(source.word.clone());
        kit::target(status, words)
    });
    kit::h_flex()
        .h(Density::Read.row() + XS * 2.0)
        .px(M)
        .py(XS)
        .bg(c.page)
        .border_t(crate::gui::theme::HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .when(inert, |bar| bar.opacity(0.6))
        // The spaces the fit's room counts: `L` after the label, `S` before the close button.
        .child(div().mr(L).child(kit::text(Type::Label, c.muted, "Party")))
        .child(kit::target(items, "party-bar-items"))
        .child(
            kit::h_flex()
                .gap(S)
                .ml(S)
                .flex_1()
                .min_w_0()
                .justify_end()
                .children(source_status)
                .child(
                    IconButton::new("party-bar-hide", icons::CLOSE, "Hide the party").on_click(
                        kit::clicked(cx, |root| {
                            root.app.sessions.party_bar = Some(false);
                        }),
                    ),
                ),
        )
        .into_any_element()
}

/// One member's parts, each drawn as the bar measured it (`measure`): its portrait, first name
/// (or initial), HP over its bar, temporary HP, its HP state's icon and word, and its numbers,
/// as `step` says; with its accessible name and its hover. The bar draws them on one line
/// (`line`); the DM screen's party tile draws them on one line or wraps them.
pub(crate) struct Parts {
    pub portrait: Option<AnyElement>,
    pub name: Option<AnyElement>,
    pub hp: AnyElement,
    pub temp: Option<AnyElement>,
    pub state: Option<AnyElement>,
    pub stats: Vec<AnyElement>,
    /// The name and every fact, with the source: the accessible name.
    pub label: String,
    /// The full name, then a fact to a line: the hover.
    pub hover: String,
}

/// One member's parts as `step` draws them.
pub(crate) fn parts(
    glance: &Glance,
    step: Step,
    party: &splat_party::party::Party,
    window: &Window,
) -> Parts {
    let c = colors();
    let name = match step.names {
        Names::Initial => glance.short_name.clone(),
        Names::First => glance.first_name.clone(),
    };
    let mut facts = glance.facts();
    if glance.by_hand {
        facts.push("Made by hand".to_owned());
    } else {
        let age = splat_party_page::most_recent_sheet(party, &glance.id).map_or_else(
            || "No successful read yet".to_owned(),
            |record| format!("Sheet last read {}", splat_party::party::record_age(record)),
        );
        if party.sheet_read_failed(&glance.id) {
            facts.push(format!("Read failed · {age}"));
        } else {
            facts.push(age);
        }
    }
    let label = format!("{} · {}", glance.name, facts.join(" · "));
    let hover = format!("{}\n{}", glance.name, facts.join("\n"));
    let portrait = step.portrait.then(|| {
        kit::portrait(glance.portrait.as_deref(), &glance.name, PORTRAIT).into_any_element()
    });
    let name = (!name.is_empty()).then(|| {
        div()
            .flex_none()
            .child(kit::text(Type::Small, c.text, name))
            .into_any_element()
    });
    let width = hp_width(window, glance);
    let hp = kit::v_flex()
        .flex_none()
        .w(width)
        .gap(px(2.0))
        .child(kit::hp::readout_in_slot(
            glance.hp,
            glance.max_hp,
            Type::Small,
            max_slot(window, glance),
        ))
        .child(kit::hp::bar(glance.hp, glance.max_hp, glance.temp, width))
        .into_any_element();
    let temp =
        (glance.temp > 0).then(|| kit::hp::temp(glance.temp, Type::Small).into_any_element());
    let state = kit::hp::word(glance.hp, glance.max_hp).map(|(icon, word, color)| {
        kit::flex_row()
            .flex_none()
            .items_center()
            .gap(XS)
            .child(
                div()
                    .icon_font(Type::Small)
                    .text_color(color)
                    .child(SharedString::new_static(icon)),
            )
            .when(step.state_word, |row| {
                row.child(kit::text(Type::Small, color, word))
            })
            .into_any_element()
    });
    let stats = glance
        .stats()
        .into_iter()
        .take(step.shown)
        .map(|(label, value)| {
            // One run of words, as it was measured: its muted label, a space, its value.
            div()
                .flex_none()
                .whitespace_nowrap()
                .ty(Type::Small)
                .text_color(c.text)
                .child(
                    gpui::StyledText::new(stat_words(label, value)).with_highlights([(
                        0..label.len(),
                        gpui::HighlightStyle {
                            color: Some(c.muted),
                            ..Default::default()
                        },
                    )]),
                )
                .into_any_element()
        })
        .collect();
    Parts {
        portrait,
        name,
        hp,
        temp,
        state,
        stats,
        label,
        hover,
    }
}

/// The parts on one line, with the spaces the bar's measure counts (`party_bar::Measured`).
pub(crate) fn line(parts: Parts) -> Vec<AnyElement> {
    let mut line = Vec::new();
    if let Some(portrait) = parts.portrait {
        line.push(div().mr(XS).child(portrait).into_any_element());
    }
    if let Some(name) = parts.name {
        line.push(div().flex_none().mr(S).child(name).into_any_element());
    }
    line.push(parts.hp);
    if let Some(temp) = parts.temp {
        line.push(div().ml(XS).child(temp).into_any_element());
    }
    if let Some(state) = parts.state {
        line.push(div().ml(S).flex_none().child(state).into_any_element());
    }
    for stat in parts.stats {
        line.push(div().ml(S).flex_none().child(stat).into_any_element());
    }
    line
}

/// Draw one preview from the whole row, clear of the HP under the pointer.
fn preview(
    row: gpui::Stateful<gpui::Div>,
    (id, focus): (ElementId, &gpui::FocusHandle),
    (words, target): (String, SharedString),
    hovered: Option<&ElementId>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Stateful<gpui::Div> {
    let show = !kit::menu::any_open(window, cx)
        && if window.last_input_was_keyboard() {
            focus.is_focused(window)
        } else {
            hovered == Some(&id)
        };
    let key = id.clone();
    let row = kit::focus::tab_stop(row, focus, kit::focus::Ring::Edge, window, cx).on_hover(
        kit::on_edit(cx, move |root, over: &bool| {
            let hovered = &mut root.pages.party.hovered_bar;
            if *over || hovered.as_ref() == Some(&key) {
                *hovered = over.then(|| key.clone());
            }
        }),
    );
    row.when(show, |row| {
        row.relative()
            .child(kit::tooltip::anchored_named(id, words, target))
    })
}

/// One member: its parts on one line. A press opens the sheet.
fn item(
    glance: &Glance,
    step: Step,
    width: Pixels,
    party: &splat_party::party::Party,
    hovered: Option<&ElementId>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let parts = parts(glance, step, party, window);
    let (label, hover) = (parts.label.clone(), parts.hover.clone());
    let id = ElementId::Name(format!("party-bar-{}", glance.id).into());
    let row = div()
        .id(id.clone())
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .w(width)
        .overflow_hidden()
        .h(Density::Read.row())
        .px(XS - theme::FOCUS_WIDTH)
        .border(theme::FOCUS_WIDTH)
        .border_color(gpui::transparent_black())
        .rounded(theme::RADIUS_CONTROL)
        .cursor_pointer()
        .hover(|row| row.bg(c.hover))
        .children(line(parts));
    let member = glance.id.clone();
    let focus = kit::focus::own_stop(&id, window, cx);
    let row = preview(
        row,
        (id, &focus),
        (hover, format!("party-bar-details-{member}").into()),
        hovered,
        window,
        cx,
    )
    .on_click(cx.listener(move |root, _, _, cx| {
        super::open_member(root, member.clone(), cx);
    }));
    kit::named_target(row, gpui::Role::Button, label).into_any_element()
}
