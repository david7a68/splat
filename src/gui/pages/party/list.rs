//! The member list: to compare the party at a glance,
//! each member's portrait, name, class and level, conditions, the compare columns (passive
//! Perception and Insight, spell DC), AC and HP with its bar.
use crate::gui::kit::RowIds as _;
use crate::gui::kit::{self, Row};
use crate::gui::theme::{M, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    Window, div, prelude::*, px,
};

const AC_WIDTH: Pixels = px(34.0);
const HP_WIDTH: Pixels = px(112.0);
const MEMBER_ROW: Pixels = px(54.0);
const ROW_PORTRAIT: Pixels = px(38.0);
/// The compare columns' headings, each with its whole name on hover and as its name; a row's name
/// gives each value with its whole name, so the keyboard reaches the words (`row`).
const COMPARE: [(&str, &str); 3] = [
    ("PER", "Passive Perception"),
    ("INS", "Passive Insight"),
    ("DC", "Spell save DC"),
];
/// The compare values' words on a row's own line, where the list is too narrow for the
/// columns: whole words, so no heading or hover is needed to read them.
const COMPARE_WORDS: [&str; 3] = ["Perception", "Insight", "DC"];
const COMPARE_WIDTH: Pixels = px(30.0);
/// A list narrower than this has no room for the compare columns: they take a line.
const COMPARE_FROM: Pixels = px(480.0);

fn numbers(cells: impl IntoIterator<Item = (Pixels, AnyElement)>) -> gpui::Div {
    div().flex().flex_row().items_center().flex_none().children(
        cells
            .into_iter()
            .map(|(width, cell)| div().w(width).flex().justify_end().child(cell)),
    )
}

/// The list's header, its rule and its rows, in a column that scrolls.
pub(super) fn list(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let wide = width - crate::gui::theme::M >= COMPARE_FROM;
    let label = |words: &'static str| kit::text(Type::Label, c.muted, words).into_any_element();
    let mut header_cells: Vec<(Pixels, AnyElement)> = Vec::new();
    if wide {
        for (word, whole) in COMPARE {
            // A keyboard stop: Tab reaches it, and focus shows its whole name as hover does. The
            // kit keeps its focus handle.
            let id = ElementId::Name(SharedString::from(format!("party-compare-{word}")));
            let heading = div()
                .id(id.clone())
                .flex()
                .items_center()
                .h(px(24.0))
                .px(XS - crate::gui::theme::FOCUS_WIDTH)
                .rounded(crate::gui::theme::RADIUS_CONTROL)
                .border(crate::gui::theme::FOCUS_WIDTH)
                .border_color(gpui::transparent_black())
                .child(label(word));
            let heading = kit::tooltip::on_focus(
                heading,
                (id, None),
                kit::focus::Ring::Edge,
                whole,
                (
                    format!("party-compare-{word}-words"),
                    gpui::Anchor::TopRight,
                ),
                window,
                cx,
            );
            let heading = kit::target(heading, format!("party-compare-{word}"));
            header_cells.push((
                COMPARE_WIDTH,
                kit::target(heading, whole).into_any_element(),
            ));
        }
    }
    header_cells.push((AC_WIDTH, label("AC")));
    // The header keeps a row's columns: the names and the compare columns, then HP against them
    // (`-S` takes back the row's gap, so the columns meet).
    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .h(px(24.0))
        .px(S)
        .gap(S)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .flex_1()
                .min_w_0()
                .child(div().flex_1().child(label("NAME")))
                .child(numbers(header_cells)),
        )
        .child(numbers([(HP_WIDTH, label("HP"))]).ml(-S));
    let party = &root.app.party;
    let reader = &party.reader;
    // One member is open: a member made by hand, else a linked member's sheet.
    let hand_selected = party.by_hand.selected;
    let unsaved = party.by_hand.unsaved();
    let selected = reader.selected.clone().filter(|_| hand_selected.is_none());
    let mut rows = Vec::new();
    for member in &reader.members {
        let record = reader.sheet(&member.id);
        let from_fights = record.and_then(|record| party.tonight_values(record));
        let level = record.map(|r| r.character.level).or(member.level);
        let classes = record.map_or_else(String::new, |r| {
            r.character
                .classes
                .iter()
                .filter_map(|class| class["name"].as_str())
                .collect::<Vec<_>>()
                .join(" / ")
        });
        let data = RowData {
            id: member.id.clone(),
            name: member.name.clone(),
            portrait: record.and_then(|record| {
                splat_party::party_sync::portrait_path(reader.local_scope()?, record)
            }),
            summary: if record.is_none() {
                "No local copy yet".to_owned()
            } else {
                splat_party_page::classes_and_level(&classes, level)
            },
            compare: splat_party_page::compare_values(record),
            hp: from_fights
                .map(|(hp, _)| hp)
                .or_else(|| record.map(|r| r.initial.hp)),
            max_hp: record.and_then(|r| r.stat("max_hp")),
            ac: record.and_then(|r| r.stat("armor_class")),
            temp: from_fights.map_or_else(|| record.map_or(0, |r| r.initial.temporary_hp), |v| v.1),
            conditions: record.map_or_else(Vec::new, splat_party::party::sheet_conditions),
            local_edits: reader.conflicts.contains_key(&member.id),
            guest: false,
            selected: selected.as_deref() == Some(member.id.as_str()),
            unsaved: false,
        };
        rows.push(data);
    }
    for member in party.by_hand.members() {
        let facts = &member.facts;
        let from_fights = party
            .tonight
            .as_ref()
            .and_then(|carry| carry.values.get(&member.id).copied());
        let known = |n: Option<i64>| n.map_or_else(|| "—".to_owned(), |n| n.to_string());
        let data = RowData {
            id: member.id.to_string(),
            name: facts.name.clone(),
            portrait: member.portrait.clone(),
            summary: splat_party_page::classes_and_level(&facts.class, facts.level),
            compare: [
                known(facts.perception),
                known(facts.insight),
                "—".to_owned(),
            ],
            hp: from_fights.map(|(hp, _)| hp).or(facts.max_hp),
            max_hp: facts.max_hp,
            ac: facts.armor_class,
            temp: from_fights.map_or(0, |(_, temp)| temp),
            conditions: Vec::new(),
            local_edits: false,
            guest: member.guest,
            selected: hand_selected == Some(member.id),
            unsaved: unsaved == Some(splat_party::members::FormOf::Member(member.id)),
        };
        rows.push(data);
    }
    let open = rows
        .iter()
        .find(|data| data.selected)
        .map(|data| data.id.clone());
    // A party is small (exempt from the scale rules): its index is built with its rows.
    let index = std::rc::Rc::new(kit::RowIndex::new(
        rows.iter()
            .map(|data| Some(SharedString::from(data.id.clone()))),
    ));
    let opened = index.clone();
    let rows = std::rc::Rc::new(rows);
    // The list's place in the window, by the row at its top (`kit::ListPlaces`).
    let place = kit::PlaceKey::new("party_members_list", root.app.campaigns.active_id());
    let placed = index.clone();
    root.pages.lists.keep(
        &place,
        root.pages.party.members.scroll(),
        rows.len(),
        |at| placed.id(at).map(|id| kit::RowKey::of(&id.to_string())),
    );
    // The members as a key list (`kit::Keys`): Up and Down move, Enter opens the sheet. A
    // member made by hand has Delete, by its key and its row's menu (`commands`); a linked
    // member has no row command, so its row opens no menu.
    let keys = kit::Keys::new(
        rows.len(),
        8,
        |root: &mut SplatRoot| &mut root.pages.party.members,
        move |root: &mut SplatRoot, row, _, cx| {
            if let Some(id) = opened.id(row) {
                open_member(root, id.to_string());
                cx.notify();
            }
        },
    )
    .start_at(open)
    .rows(move |_| index.clone(), commands);
    let row_keys = keys.clone();
    let list = keys.fill(
        "party_members_list",
        "Party members",
        root,
        cx.processor(move |_root, range: std::ops::Range<usize>, _, cx| {
            range
                .filter_map(|at| {
                    let data = rows.get(at)?.clone();
                    Some(row(data, wide, (&row_keys, at), cx))
                })
                .collect::<Vec<_>>()
        }),
        cx,
    );
    div()
        .flex()
        .flex_col()
        .size_full()
        .pr(crate::gui::theme::M)
        .child(header)
        .child(kit::rule())
        .child(div().flex_1().min_h_0().child(list))
        .into_any_element()
}

/// What member `id` offers from its row's keys and its menu: Delete, for a member made by hand,
/// with its Undo under the page (`ByHand::delete`). It waits while that member's form has
/// unsaved values. A linked member's note belongs to the sync: it has none.
fn commands(root: &mut SplatRoot, id: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    use splat_party::members::{FormOf, SAVE_OR_DISCARD};
    let by_hand = &root.app.party.by_hand;
    let Some(member) = uuid::Uuid::parse_str(id)
        .ok()
        .and_then(|id| by_hand.member(id))
    else {
        return Vec::new();
    };
    let id = member.id;
    let unsaved = by_hand.unsaved() == Some(FormOf::Member(id));
    vec![
        kit::RowCommand::keyed(
            kit::RowAction::Delete,
            "Delete",
            move |root: &mut SplatRoot, _, cx| {
                root.app.party.by_hand.delete(id);
                cx.notify();
            },
        )
        .blocked(unsaved.then_some(SAVE_OR_DISCARD))
        .destructive(),
    ]
}

/// Open the member `id`'s sheet, as a press on its row does.
fn open_member(root: &mut SplatRoot, id: String) {
    root.app.party.choose(id);
    root.pages.party.search.clear();
    root.pages.party.sheet_open = true;
}

/// What one member's row shows, whatever the member's source.
#[derive(Clone)]
struct RowData {
    /// The id `Party::choose` takes: a linked member's D&D Beyond id, or a hand-made member's.
    id: String,
    name: String,
    portrait: Option<std::path::PathBuf>,
    /// Class and level.
    summary: String,
    /// Passive Perception, passive Insight and spell DC (`COMPARE`).
    compare: [String; 3],
    hp: Option<i64>,
    max_hp: Option<i64>,
    ac: Option<i64>,
    temp: i64,
    conditions: Vec<String>,
    local_edits: bool,
    guest: bool,
    selected: bool,
    /// Its form has values that are not saved (`ByHand::unsaved`).
    unsaved: bool,
}

/// One member's row, with its rule under it.
fn row(
    data: RowData,
    wide: bool,
    (keys, at): (&kit::Keys<SplatRoot>, usize),
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let RowData {
        id,
        name: member_name,
        portrait,
        summary,
        compare,
        hp,
        max_hp,
        ac,
        temp,
        conditions,
        local_edits,
        guest,
        selected,
        unsaved,
    } = data;
    // The values a member has: a spell DC only for a caster. The narrow line uses the short words;
    // the row's name the whole ones.
    let values = |words: &dyn Fn(usize) -> &'static str| {
        compare
            .iter()
            .enumerate()
            .filter(|(at, value)| *at != 2 || value.as_str() != "—")
            .map(|(at, value)| format!("{} {value}", words(at)))
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let compared = values(&|at| COMPARE_WORDS[at]);
    let compared_whole = values(&|at| COMPARE[at].1);
    let known = |n: Option<i64>| n.map_or_else(|| "?".to_owned(), |n| n.to_string());
    let name = format!(
        "{member_name}{}{} · {summary} · {compared_whole} · HP {} · AC {}{}",
        if guest { " · Guest" } else { "" },
        if local_edits { " · Local edits" } else { "" },
        splat_party::combat_sync::fraction(known(hp), known(max_hp)),
        known(ac),
        conditions
            .iter()
            .map(|condition| format!(" · {condition}"))
            .collect::<String>(),
    );
    // The detail's words on one line at their own width; each status keeps its words whole.
    let status = |status: kit::Status| div().flex_none().child(kit::status(&status));
    let mut detail = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_none()
        .whitespace_nowrap()
        .child(kit::text(Type::Small, c.muted, summary));
    if guest {
        detail = detail
            .child(kit::text(Type::Small, c.muted, " · "))
            .child(status(kit::Status::new(icons::PARTY, "Guest", c.muted)));
    }
    if local_edits {
        detail = detail
            .child(kit::text(Type::Small, c.muted, " · "))
            .child(status(kit::Status::new(
                icons::DRAFT,
                "Local edits",
                c.document.unsaved,
            )));
    }
    match crate::design::hp_state(hp, max_hp) {
        crate::design::HpState::Bloodied => {
            detail = detail
                .child(kit::text(Type::Small, c.muted, " · "))
                .child(status(kit::Status::new(
                    icons::BLOODIED,
                    "Bloodied",
                    c.hp.bloodied,
                )));
        }
        crate::design::HpState::Zero => {
            detail = detail.child(kit::text(Type::Small, c.hp.zero, " · 0 HP"));
        }
        _ => {}
    }
    for condition in &conditions {
        detail = detail.child(kit::text(
            Type::Small,
            c.participant.condition,
            format!(" · {condition}"),
        ));
    }
    let mut cells: Vec<(Pixels, AnyElement)> = Vec::new();
    if wide {
        for value in &compare {
            cells.push((
                COMPARE_WIDTH,
                kit::text(Type::Numeral, c.muted, value.clone()).into_any_element(),
            ));
        }
    }
    cells.push((
        AC_WIDTH,
        kit::text(Type::Numeral, c.text, known(ac)).into_any_element(),
    ));
    // The compare columns and AC on the name's line, and the detail line under them, as wide as
    // the row less HP and `M` before it, so a long detail ("Bloodied · Poisoned") is whole.
    let detail_name = format!("{member_name} detail");
    let detail = kit::target(
        div()
            .flex()
            .flex_row()
            .overflow_hidden()
            .mr(M - S)
            .child(kit::target(detail, format!("{detail_name} words"))),
        detail_name,
    );
    let mut readout = div().flex().flex_row().items_baseline().gap(S);
    if temp > 0 {
        readout = readout.child(kit::hp::temp(temp, Type::Numeral));
    }
    readout = readout.child(kit::hp::readout(
        hp,
        max_hp,
        Type::NumeralLarge,
        Type::Numeral,
    ));
    let hp_cell = (
        HP_WIDTH,
        div()
            .flex()
            .flex_col()
            .items_end()
            .gap(XS)
            .child(readout)
            .child(kit::hp::bar(hp, max_hp, temp, px(86.0)))
            .into_any_element(),
    );
    let element = ElementId::Name(SharedString::from(format!("party-member-{id}")));
    let row = Row::new(element, name)
        .height(if wide {
            MEMBER_ROW
        } else {
            MEMBER_ROW + px(16.0)
        })
        .listed(keys.listed())
        .selected(selected)
        .unsaved(unsaved)
        .on_click({
            let keys = keys.clone();
            cx.listener(move |root, _, window, cx| keys.act(root, at, window, cx))
        })
        .child(kit::portrait(
            portrait.as_deref(),
            &member_name,
            ROW_PORTRAIT,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(div().flex_1().min_w_0().child(kit::text::one_line(
                            Type::Name,
                            c.text,
                            member_name.clone(),
                        )))
                        .child(numbers(cells)),
                )
                .child(detail)
                .when_some((!wide).then_some(compared), |column, compared| {
                    column.child(kit::text(Type::Small, c.muted, compared))
                }),
        )
        .child(numbers([hp_cell]).ml(-S));
    div()
        .border_b(crate::gui::theme::HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .child(row)
        .into_any_element()
}
