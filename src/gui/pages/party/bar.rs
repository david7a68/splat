//! The party at a glance, below the Session page while a session is played.
use crate::gui::kit::{self, IconButton, Link, WithTooltip as _};
use crate::gui::theme::{Density, L, M, S, Type, TypeExt, XS, colors};
use crate::gui::{SplatRoot, icons, theme};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    Window, div, prelude::*, px,
};
use splat_party::combat_sync::fraction;
use splat_party::party_bar::{self, Glance, Measured, Names, Step, known};
use std::sync::Arc;

const PORTRAIT: Pixels = px(24.0);

fn small(window: &Window, words: &str) -> Pixels {
    kit::measure::width(window, Type::Small, words)
}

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

pub(crate) fn count_words(count: usize) -> String {
    format!("{count} cond.")
}

pub(crate) fn measure(window: &Window, glance: &Glance) -> Measured {
    kit::key_list::visit(1);
    let small = |words: &str| f32::from(small(window, words));
    let icon = |glyph: &str| f32::from(kit::measure::icon_width(window, Type::Small, glyph));
    let beside = f32::from(XS);
    let named = !glance.first_name.is_empty();
    let state = kit::hp::word(glance.hp, glance.max_hp);
    let temp = |word| (glance.temp > 0).then(|| small(&kit::hp::temp_words(glance.temp, word)));
    let stats = glance.stats().into_iter();
    Measured {
        first: named.then(|| small(&glance.first_name)),
        initial: named.then(|| small(&glance.short_name)),
        hp: f32::from(hp_width(window, glance)),
        temp: temp(true),
        short_temp: temp(false),
        full_word: state.map(|(glyph, word, _)| icon(glyph) + beside + small(word)),
        icon_word: state.map(|(glyph, _, _)| icon(glyph)),
        stats: stats
            .map(|(label, value)| small(&stat_words(label, value)))
            .collect(),
        conditions: small(&glance.condition_words()),
        count: match glance.conditions.len() {
            0 => 0.0,
            count => small(&count_words(count)),
        },
        words: format!("{} · {}", glance.name, glance.facts().swap_remove(0)),
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let (glances, measured) = super::measured(root, window);
    let source = root.app.party.glance_source(&glances);
    let bar_width = window.viewport_size().width - root.rail_width(window, cx) - M * 2.0;
    let room = bar_width - Density::Read.control() - S;
    let more_width = |hidden: usize| small(window, &format!("{hidden} more"));
    let more = |hidden| f32::from(more_width(hidden));
    let (step, kept) = party_bar::fit(&measured, f32::from(room), f32::from(M), more);
    let widths: Vec<_> = measured[..kept]
        .iter()
        .map(|item| px(item.width(step)))
        .collect();
    let mut used = M * kept.saturating_sub(1) as f32;
    used = widths.iter().fold(used, |sum, width| sum + *width);
    let hidden = &measured[kept..];
    if !hidden.is_empty() {
        used += M + more_width(hidden.len());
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
        .children((!hidden.is_empty()).then(|| more_members(hidden, glances, cx)));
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
        .child(kit::target(items, "party-bar-items"))
        .child(end.children(source).child(hide))
        .into_any_element()
}

fn more_members(
    hidden: &[Measured],
    glances: Arc<Vec<Glance>>,
    cx: &Context<SplatRoot>,
) -> kit::MenuButton {
    let count = hidden.len();
    let names = Vec::from_iter(hidden.iter().map(|member| member.words.as_str()));
    let link = Link::new("party-bar-more", format!("{count} more")).small();
    let link = link.hint(names.join("\n"));
    let view = cx.weak_entity();
    kit::MenuButton::link("party-bar-members", link).items_when_open(move || {
        let hidden = glances[glances.len() - count..].iter();
        let items = hidden.map(|member| {
            let (id, view) = (member.id.clone(), view.clone());
            let item = kit::MenuItem::keyed(id.clone(), member.name.clone());
            let item = item.detail(member.facts().swap_remove(0));
            item.on_click(move |_, _, cx| {
                let _ = view.update(cx, |root, cx| super::open_member(root, id.clone(), cx));
            })
        });
        items.collect()
    })
}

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
    let label = std::mem::take(&mut parts.label);
    let hover = SharedString::from(std::mem::take(&mut parts.hover));
    let id = SharedString::from(format!("party-bar-{}", glance.id));
    let focus = kit::focus::own_stop(&ElementId::Name(id.clone()), window, cx);
    let keyboard = focus.is_focused(window) && window.last_input_was_keyboard();
    let details = format!("party-bar-details-{}", glance.id);
    let tip = (keyboard && !kit::menu::any_open(window, cx))
        .then(|| kit::tooltip::anchored_named("party-bar-tip", hover.clone(), details));
    let row = cell(ElementId::Name(id))
        .w(width)
        .overflow_hidden()
        .children(line(parts));
    let member = glance.id.clone();
    let row = kit::focus::tab_stop(row, &focus, kit::focus::Ring::Edge, window, cx)
        .with_tooltip(hover)
        .relative()
        .children(tip)
        .on_click(
            cx.listener(move |root, _, _, cx| _ = super::open_member(root, member.clone(), cx)),
        );
    kit::named_target(row, gpui::Role::Button, label).into_any_element()
}

pub(crate) struct Parts {
    pub portrait: Option<AnyElement>,
    pub name: Option<AnyElement>,
    pub hp: AnyElement,
    pub temp: Option<AnyElement>,
    pub state: Option<AnyElement>,
    pub stats: Vec<AnyElement>,
    pub label: String,
    pub hover: String,
}

/// Where a member's other numbers come from, and from when they are.
pub(super) fn sheet_source(party: &splat_party::party::Party, glance: &Glance) -> Vec<String> {
    if glance.by_hand {
        return vec!["Made by hand".to_owned()];
    }
    let age = party.sheet(&glance.id).map_or_else(
        || "No successful read yet".to_owned(),
        |record| format!("Sheet last read {}", splat_party::party::record_age(record)),
    );
    let fault = party.sheet_fault(&glance.id).map(str::to_owned);
    fault.into_iter().chain([age]).collect()
}

pub(crate) fn parts(
    glance: &Glance,
    step: Step,
    party: &splat_party::party::Party,
    window: &Window,
) -> Parts {
    let c = colors();
    let mut facts = glance.facts();
    facts.extend(sheet_source(party, glance));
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
    let readout = kit::hp::readout_in_slot(now, max, max_slot(window, glance));
    let hp = kit::v_flex()
        .flex_none()
        .w(width)
        .gap(px(2.0))
        .child(readout)
        .child(kit::hp::bar(now, max, glance.temp, width));
    let state = kit::hp::word(now, max).map(|(icon, word, color)| {
        let word = step.state_word.then(|| kit::text(Type::Small, color, word));
        let icon = SharedString::new_static(icon);
        let state = kit::flex_row()
            .flex_none()
            .items_center()
            .gap(XS)
            .child(div().icon_font(Type::Small).text_color(color).child(icon))
            .children(word);
        kit::target(state, format!("{} state", glance.name)).into_any_element()
    });
    let stats = glance
        .stats()
        .into_iter()
        .take(step.shown)
        .map(|(label, value)| {
            let muted = gpui::HighlightStyle {
                color: Some(c.muted),
                ..Default::default()
            };
            let words = gpui::StyledText::new(stat_words(label, value))
                .with_highlights([(0..label.len(), muted)]);
            let stat = div().flex_none().whitespace_nowrap();
            let stat = stat.ty(Type::Small).text_color(c.text).child(words);
            kit::target(stat, format!("{} {label}", glance.name)).into_any_element()
        });
    let portrait = || kit::portrait(glance.portrait.as_deref(), &glance.name, PORTRAIT);
    let temp = || {
        let words = kit::hp::temp(glance.temp, step.state_word);
        kit::target(words, format!("{} temporary HP", glance.name))
    };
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
