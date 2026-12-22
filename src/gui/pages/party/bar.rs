//! The party at a glance, below the Session page while a session is played.
use crate::gui::kit::{self, IconButton, WithTooltip as _};
use crate::gui::theme::{Density, L, M, S, Type, TypeExt, XS, colors};
use crate::gui::{SplatRoot, icons, theme};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    Window, div, prelude::*, px,
};
use splat_party::combat_sync::fraction;
use splat_party::party_bar::{self, Glance, Measured, Names, Step, known};

const PORTRAIT: Pixels = px(24.0);

fn small(window: &Window, words: &str) -> Pixels {
    kit::measure::width(window, Type::Small, words)
}

/// The maximum's slot in the HP readout: three digits at least.
fn max_slot(window: &Window, glance: &Glance) -> Pixels {
    let max = known(glance.max_hp);
    let digits = "0".repeat(3.max(max.len()));
    small(window, &digits).max(small(window, &fraction("", &max)))
}

fn hp_width(window: &Window, glance: &Glance) -> Pixels {
    let current = kit::hp::current_type(glance.hp, glance.max_hp);
    kit::measure::width(window, current, &known(glance.hp)) + max_slot(window, glance)
}

fn stat_words(label: &str, value: Option<i64>) -> String {
    format!("{label} {}", known(value))
}

/// One member's parts, measured in the bar's type.
pub(crate) fn measure(window: &Window, glance: &Glance) -> Measured {
    let small = |words: &str| f32::from(small(window, words));
    let icon = |glyph: &str| f32::from(kit::measure::icon_width(window, Type::Small, glyph));
    let beside = f32::from(XS);
    let named = !glance.first_name.is_empty();
    let state = kit::hp::word(glance.hp, glance.max_hp);
    let temp = || icon(icons::TEMP_HP) + beside + small(&format!("+{}", glance.temp));
    let stats = glance.stats().into_iter();
    Measured {
        first: named.then(|| small(&glance.first_name)),
        initial: named.then(|| small(&glance.short_name)),
        hp: f32::from(hp_width(window, glance)),
        temp: (glance.temp > 0).then(temp),
        full_word: state.map(|(glyph, word, _)| icon(glyph) + beside + small(word)),
        icon_word: state.map(|(glyph, _, _)| icon(glyph)),
        stats: stats
            .map(|(label, value)| small(&stat_words(label, value)))
            .collect(),
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    root.pages.party.fight.set(super::open_fight(&root.app));
    let glances = super::glances(root);
    let source = root.app.party.glance_source(&glances);
    let bar_width = window.viewport_size().width - root.rail_width(window, cx) - M * 2.0;
    let label = kit::measure::width(window, Type::Label, "PARTY");
    let room = bar_width - label - L - Density::Read.control() - S;
    let more_width = |hidden: usize| small(window, &format!("{hidden} more"));
    let measured: Vec<Measured> = glances.iter().map(|g| measure(window, g)).collect();
    let more = |hidden| f32::from(more_width(hidden));
    let (step, kept) = party_bar::fit(&measured, f32::from(room), f32::from(M), more);
    // The source takes only the room that the items leave.
    let widths: Vec<_> = measured[..kept]
        .iter()
        .map(|item| px(item.width(step)))
        .collect();
    let mut used = M * kept.saturating_sub(1) as f32;
    used = widths.iter().fold(used, |sum, width| sum + *width);
    let hidden = &glances[kept..];
    if !hidden.is_empty() {
        used += M + more_width(hidden.len()) + XS * 2.0;
    }
    let icon = kit::measure::icon_width(window, Type::Small, source.icon);
    let source_width = |words: &str| icon + XS + small(window, words);
    let words = [source.word.as_str(), source.short];
    let words = words
        .into_iter()
        .find(|words| source_width(words) <= room - used - L);
    let beside = words.map_or(px(0.0), |words| source_width(words) + S);
    let shown = glances.iter().zip(widths);
    let shown: Vec<_> = shown
        .map(|(glance, width)| item(root, glance, step, width, window, cx))
        .collect();
    let items = kit::h_flex()
        .gap(M)
        .flex_none()
        .w(room - beside)
        .overflow_hidden()
        .children(shown)
        .children((!hidden.is_empty()).then(|| more_members(root, hidden, window, cx)));
    let source = words.map(|words| {
        let color = theme::color(source.color);
        let status = kit::status(&kit::Status::new(source.icon, words.to_owned(), color));
        let status = div().id("party-bar-source").child(status);
        kit::target(status.with_tooltip(source.word.clone()), words.to_owned())
    });
    let hide =
        IconButton::new("party-bar-hide", icons::CLOSE, "Hide the party")
            .on_click(kit::clicked(cx, |root| {
                root.app.sessions.party_bar = Some(false)
            }));
    let end = kit::h_flex().gap(S).ml(S).flex_1().min_w_0().justify_end();
    kit::h_flex()
        .h(Density::Read.row() + XS * 2.0)
        .px(M)
        .py(XS)
        .bg(c.page)
        .border_t(theme::HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .when(root.app.window_dialog_open(), |bar| bar.opacity(0.6))
        // The room above counts these spaces.
        .child(div().mr(L).child(kit::text(Type::Label, c.muted, "Party")))
        .child(kit::target(items, "party-bar-items"))
        .child(end.children(source).child(hide))
        .into_any_element()
}

/// `2 more`: a hover or the keyboard shows the names, and a press opens them as a menu.
fn more_members(
    root: &SplatRoot,
    hidden: &[Glance],
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let lines = hidden
        .iter()
        .map(|glance| format!("{} · {}", glance.name, glance.facts()[0]));
    let lines: Vec<String> = lines.collect();
    let count = format!("{} more", hidden.len());
    let menu_id = ElementId::from("party-bar-members");
    let opener = menu_id.clone();
    let more = cell("party-bar-more".into()).child(kit::secondary_text(count.clone()));
    let words = lines.join("\n");
    let more = preview(
        root,
        more,
        "party-bar-more",
        (words, "party-bar-more-list"),
        window,
        cx,
    )
    .on_click(move |_, window, cx| kit::menu::open_popup(opener.clone(), window, cx));
    let label = format!("{count}: {}", lines.join("; "));
    let more = kit::named_target(more, gpui::Role::Button, label);
    let stack = kit::v_flex().flex_none().child(kit::target(more, count));
    if !kit::menu::is_open(&menu_id, window, cx) {
        return stack.into_any_element();
    }
    let items = hidden.iter().map(|member| {
        let id = member.id.clone();
        kit::MenuItem::keyed(id.clone(), member.name.clone())
            .detail(member.facts()[0].clone())
            .on_click(cx.listener(move |root, _, _, cx| super::open_member(root, id.clone(), cx)))
    });
    let menu = items.fold(kit::LayerMenu::new(menu_id), kit::LayerMenu::item);
    menu.on_trigger(stack).into_any_element()
}

/// One pressable cell of the bar. Its focus ring is inside the measured `XS` sides.
fn cell(id: ElementId) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .flex_none()
        .h(Density::Read.row())
        .px(XS - theme::FOCUS_WIDTH)
        .rounded(theme::RADIUS_CONTROL)
        .border(theme::FOCUS_WIDTH)
        .border_color(gpui::transparent_black())
        .cursor_pointer()
        .hover(|row| row.bg(colors().hover))
}

fn item(
    root: &SplatRoot,
    glance: &Glance,
    step: Step,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut parts = parts(glance, step, &root.app.party, window);
    let (label, hover) = (
        std::mem::take(&mut parts.label),
        std::mem::take(&mut parts.hover),
    );
    let id = format!("party-bar-{}", glance.id);
    let row = cell(ElementId::Name(id.clone().into()))
        .w(width)
        .overflow_hidden();
    let row = row.children(line(parts));
    let details = format!("party-bar-details-{}", glance.id);
    let member = glance.id.clone();
    let row = preview(root, row, &id, (hover, &details), window, cx)
        .on_click(cx.listener(move |root, _, _, cx| super::open_member(root, member.clone(), cx)));
    kit::named_target(row, gpui::Role::Button, label).into_any_element()
}

/// The whole row shows one preview, clear of the HP under the pointer.
fn preview(
    root: &SplatRoot,
    row: gpui::Stateful<gpui::Div>,
    id: &str,
    (words, target): (String, &str),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Stateful<gpui::Div> {
    let id = ElementId::Name(id.to_owned().into());
    let focus = kit::focus::own_stop(&id, window, cx);
    let here = if window.last_input_was_keyboard() {
        focus.is_focused(window)
    } else {
        root.pages.party.hovered_bar.as_ref() == Some(&id)
    };
    let show = here && !kit::menu::any_open(window, cx);
    let key = id.clone();
    let hover = kit::on_edit(cx, move |root: &mut SplatRoot, over: &bool| {
        let hovered = &mut root.pages.party.hovered_bar;
        if *over || hovered.as_ref() == Some(&key) {
            *hovered = over.then(|| key.clone());
        }
    });
    let target = SharedString::from(target.to_owned());
    kit::focus::tab_stop(row, &focus, kit::focus::Ring::Edge, window, cx)
        .on_hover(hover)
        .when(show, |row| {
            row.relative()
                .child(kit::tooltip::anchored_named(id, words, target))
        })
}

/// One member's parts, each drawn as `measure` measured it. The bar draws them on one line, and
/// the DM screen's party tile in columns.
pub(crate) struct Parts {
    pub portrait: Option<AnyElement>,
    pub name: Option<AnyElement>,
    pub hp: AnyElement,
    pub temp: Option<AnyElement>,
    pub state: Option<AnyElement>,
    pub stats: Vec<AnyElement>,
    /// The name and every fact: the accessible name.
    pub label: String,
    /// The same, a fact to a line.
    pub hover: String,
}

pub(crate) fn parts(
    glance: &Glance,
    step: Step,
    party: &splat_party::party::Party,
    window: &Window,
) -> Parts {
    let c = colors();
    let mut facts = glance.facts();
    if glance.by_hand {
        facts.push("Made by hand".to_owned());
    } else {
        let age = party.sheet(&glance.id).map_or_else(
            || "No successful read yet".to_owned(),
            |record| format!("Sheet last read {}", splat_party::party::record_age(record)),
        );
        let failed = party.sheet_read_failed(&glance.id);
        facts.push(if failed {
            format!("Read failed · {age}")
        } else {
            age
        });
    }
    let name = match step.names {
        Names::Initial => &glance.short_name,
        Names::First => &glance.first_name,
    };
    let name = (!name.is_empty()).then(|| {
        let name = kit::text(Type::Small, c.text, name.clone());
        div().flex_none().child(name).into_any_element()
    });
    let (now, max) = (glance.hp, glance.max_hp);
    let width = hp_width(window, glance);
    let readout = kit::hp::readout_in_slot(now, max, Type::Small, max_slot(window, glance));
    let hp = kit::v_flex()
        .flex_none()
        .w(width)
        .gap(px(2.0))
        .child(readout)
        .child(kit::hp::bar(now, max, glance.temp, width));
    let state = kit::hp::word(now, max).map(|(icon, word, color)| {
        let word = step.state_word.then(|| kit::text(Type::Small, color, word));
        let icon = SharedString::new_static(icon);
        kit::flex_row()
            .flex_none()
            .items_center()
            .gap(XS)
            .child(div().icon_font(Type::Small).text_color(color).child(icon))
            .children(word)
            .into_any_element()
    });
    let stats = glance
        .stats()
        .into_iter()
        .take(step.shown)
        .map(|(label, value)| {
            // One run of words, as it was measured.
            let muted = gpui::HighlightStyle {
                color: Some(c.muted),
                ..Default::default()
            };
            let words = gpui::StyledText::new(stat_words(label, value))
                .with_highlights([(0..label.len(), muted)]);
            div()
                .flex_none()
                .whitespace_nowrap()
                .ty(Type::Small)
                .text_color(c.text)
                .child(words)
                .into_any_element()
        });
    let portrait = || kit::portrait(glance.portrait.as_deref(), &glance.name, PORTRAIT);
    let temp = || kit::hp::temp(glance.temp, Type::Small);
    Parts {
        portrait: step.portrait.then(|| portrait().into_any_element()),
        name,
        hp: hp.into_any_element(),
        temp: (glance.temp > 0).then(|| temp().into_any_element()),
        state,
        stats: stats.collect(),
        label: format!("{} · {}", glance.name, facts.join(" · ")),
        hover: format!("{}\n{}", glance.name, facts.join("\n")),
    }
}

/// The parts on one line, with the spaces that `Measured::width` counts.
fn line(parts: Parts) -> impl Iterator<Item = AnyElement> {
    let after = |gap: Pixels| {
        move |part: AnyElement| div().flex_none().ml(gap).child(part).into_any_element()
    };
    let before = |gap: Pixels| {
        move |part: AnyElement| div().flex_none().mr(gap).child(part).into_any_element()
    };
    let portrait = parts.portrait.map(before(XS)).into_iter();
    portrait
        .chain(parts.name.map(before(S)))
        .chain([parts.hp])
        .chain(parts.temp.map(after(XS)))
        .chain(parts.state.map(after(S)))
        .chain(parts.stats.into_iter().map(after(S)))
}
