//! The member list: to compare the party at a glance,
//! each member's portrait, name, class and level, conditions, the compare columns (passive
//! Perception and Insight, spell DC), AC and HP with its bar.
use crate::gui::kit::RowIds as _;
use crate::gui::kit::{self, Row};
use crate::gui::theme::{FOCUS_WIDTH, M, MIN_TARGET, S, SCROLL_BAR_WIDTH, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    Window, div, prelude::*, px,
};

const HP_WIDTH: Pixels = px(112.0);
const MEMBER_ROW: Pixels = px(54.0);
const ROW_PORTRAIT: Pixels = px(38.0);
/// The compare columns' headings, each with its whole name on hover and as its name; a row's name
/// gives each value with its whole name, so the keyboard reaches the words (`row`).
const COMPARE: [(&str, &str); 3] = [
    ("PP", "Passive Perception"),
    ("INS", "Passive Insight"),
    ("DC", "Spell save DC"),
];
const STAT_WIDTH: Pixels = px(32.0);
/// At this width the name has room beside all four stats. AC and PP stay together below it.
const COMPARE_FROM: Pixels = px(480.0);

fn stat(cell: impl IntoElement) -> gpui::Div {
    kit::h_flex()
        .flex_none()
        .w(STAT_WIDTH)
        .justify_center()
        .child(cell)
}

/// The list's header, its rule and its rows, in a column that scrolls.
pub(super) fn list(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let wide = width >= COMPARE_FROM;
    let label = |words: &'static str| kit::text(Type::Label, c.muted, words);
    // Match the key list's focus frame, scroll lane and row padding.
    let mut header = kit::h_flex()
        .h(MIN_TARGET)
        .pl(S + FOCUS_WIDTH)
        .pr(S + FOCUS_WIDTH + SCROLL_BAR_WIDTH)
        .child(div().flex_1().child(label("NAME")));
    for (word, whole) in [("AC", "Armor class")]
        .into_iter()
        .chain(COMPARE.into_iter().take(if wide { 3 } else { 1 }))
    {
        let id = ElementId::Name(format!("party-compare-{word}").into());
        let heading = div()
            .id(id.clone())
            .flex()
            .items_center()
            .justify_center()
            .size(MIN_TARGET)
            .rounded(crate::gui::theme::RADIUS_CONTROL)
            .border(FOCUS_WIDTH)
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
        header = header.child(stat(kit::target(heading, whole)));
    }
    let header = header.child(kit::h_flex().w(HP_WIDTH).justify_end().child(label("HP")));
    let party = &root.app.party;
    let reader = &party.reader;
    // One member is open: a member made by hand, else a linked member's sheet.
    let hand_selected = party.by_hand.selected;
    let unsaved = party.by_hand.unsaved();
    let selected = party.selected_sheet().filter(|_| !reader.inventory.open());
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
            local_edits: reader.conflicts.contains_key(&member.id)
                || party.combat_for(&member.id).is_some_and(|sync| {
                    sync.state() == splat_party::combat_sync::SyncState::Conflict
                }),
            guest: false,
            manual: false,
            selected: selected == Some(member.id.as_str()),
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
            manual: !reader.members.is_empty(),
            selected: hand_selected == Some(member.id),
            unsaved: unsaved == Some(splat_party::members::FormOf::Member(member.id)),
        };
        rows.push(data);
    }
    let shared = root.app.settings.campaign_session().1.is_some() && reader.local_scope().is_some();
    let count = rows.len() + usize::from(shared);
    let inventory = reader.inventory.open();
    let summary = reader.inventory.count().map_or_else(
        || "D&D Beyond".to_owned(),
        |n| {
            let bags = reader.inventory.containers();
            let stacks = n - bags;
            let summary = if stacks == 1 {
                "1 stack".into()
            } else {
                format!("{stacks} stacks")
            };
            match bags {
                0 => summary,
                1 => format!("{summary} · 1 container"),
                _ => format!("{summary} · {bags} containers"),
            }
        },
    );
    let open = rows
        .iter()
        .find(|data| data.selected)
        .map(|data| data.id.clone())
        .or_else(|| inventory.then(|| "inventory".to_owned()));
    // A party is small (exempt from the scale rules): its index is built with its rows.
    let index = std::rc::Rc::new(kit::RowIndex::new(
        rows.iter()
            .map(|data| Some(SharedString::from(data.id.clone())))
            .chain(shared.then_some(Some("inventory".into()))),
    ));
    let opened = index.clone();
    let rows = std::rc::Rc::new(rows);
    // The list's place in the window, by the row at its top (`kit::ListPlaces`).
    let place = kit::PlaceKey::new("party_members_list", root.app.campaigns.active_id());
    let placed = index.clone();
    root.pages
        .lists
        .keep(&place, root.pages.party.members.scroll(), count, |at| {
            placed.id(at).map(|id| kit::RowKey::of(&id.to_string()))
        });
    // The members as a key list (`kit::Keys`): Up and Down move, Enter opens the sheet. A
    // member made by hand has Delete, by its key and its row's menu (`commands`); a linked
    // member has no row command, so its row opens no menu.
    let keys = kit::Keys::new(
        count,
        8,
        |root: &mut SplatRoot| &mut root.pages.party.members,
        move |root: &mut SplatRoot, row, _, cx| {
            if let Some(id) = opened.id(row) {
                if id.as_ref() == "inventory" {
                    super::inventory::open(root);
                    cx.notify();
                } else {
                    super::open_member(root, id.to_string(), cx);
                }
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
                    if at == rows.len() && shared {
                        let keys = row_keys.clone();
                        return Some(
                            Row::new("party-shared", "Party inventory")
                                .height(if wide {
                                    MEMBER_ROW
                                } else {
                                    MEMBER_ROW + px(16.0)
                                })
                                .listed(keys.listed())
                                .selected(inventory)
                                .on_click(cx.listener(move |root, _, window, cx| {
                                    keys.act(root, at, window, cx)
                                }))
                                .child(
                                    kit::h_flex()
                                        .w(ROW_PORTRAIT)
                                        .justify_center()
                                        .child(kit::icon(icons::LOOT, Type::Heading, c.muted)),
                                )
                                .child(kit::text(Type::Name, c.text, "Party inventory").flex_none())
                                .child(
                                    kit::text::one_line(Type::Small, c.muted, summary.clone())
                                        .min_w_0(),
                                )
                                .into_any_element(),
                        );
                    }
                    let data = rows.get(at)?.clone();
                    Some(row(data, wide, (&row_keys, at), cx))
                })
                .collect::<Vec<_>>()
        }),
        cx,
    );
    kit::v_flex()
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
    /// Mark manually added members when both sources share the roster.
    manual: bool,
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
        manual,
        selected,
        unsaved,
    } = data;
    let compared = if compare[2] == "—" {
        format!("Insight {}", compare[1])
    } else {
        format!("Insight {} · DC {}", compare[1], compare[2])
    };
    let compared_whole = compare
        .iter()
        .zip(COMPARE)
        .filter(|(value, (word, _))| *word != "DC" || value.as_str() != "—")
        .map(|(value, (_, whole))| format!("{whole} {value}"))
        .collect::<Vec<_>>()
        .join(" · ");
    let known = |n: Option<i64>| n.map_or_else(|| "?".to_owned(), |n| n.to_string());
    let name = format!(
        "{member_name}{}{}{} · {summary} · {compared_whole} · HP {} · AC {}{}",
        if guest { " · Guest" } else { "" },
        if manual { " · Made by hand" } else { "" },
        if local_edits { " · Local edits" } else { "" },
        splat_party::combat_sync::fraction(known(hp), known(max_hp)),
        known(ac),
        conditions
            .iter()
            .map(|condition| format!(" · {condition}"))
            .collect::<String>(),
    );
    // The detail's words on one line at their own width; each status keeps its words whole.
    let status = |status: kit::Status| kit::status(&status).flex_none().into_any_element();
    let mut detail = kit::h_flex()
        .flex_none()
        .whitespace_nowrap()
        .child(kit::secondary_text(summary));
    if guest {
        detail = detail
            .child(kit::secondary_text(" · "))
            .child(status(kit::Status::new(icons::PARTY, "Guest", c.muted)));
    }
    if local_edits {
        detail = detail
            .child(kit::secondary_text(" · "))
            .child(status(kit::Status::new(
                icons::DRAFT,
                "Local edits",
                c.document.unsaved,
            )));
    }
    match crate::design::hp_state(hp, max_hp) {
        crate::design::HpState::Bloodied => {
            detail = detail
                .child(kit::secondary_text(" · "))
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
    // On compact rows the comparison line has more room for conditions and source.
    let mut extra = kit::h_flex()
        .whitespace_nowrap()
        .child(kit::secondary_text(compared));
    let info = if wide { &mut detail } else { &mut extra };
    if manual {
        info.extend([
            kit::secondary_text(" · ").into_any_element(),
            status(kit::Status::new(icons::EDIT, "Made by hand", c.muted)),
        ]);
    }
    for condition in &conditions {
        info.extend([kit::text(
            Type::Small,
            c.participant.condition,
            format!(" · {condition}"),
        )
        .into_any_element()]);
    }
    let stats = kit::h_flex()
        .flex_none()
        .child(stat(kit::text(Type::Numeral, c.text, known(ac))))
        .children(
            compare
                .into_iter()
                .take(if wide { 3 } else { 1 })
                .map(|value| stat(kit::text(Type::Numeral, c.muted, value))),
        );
    // The compare columns and AC on the name's line, and the detail line under them, as wide as
    // the row less HP and `M` before it, so a long detail ("Bloodied · Poisoned") is whole.
    let detail_name = format!("{member_name} detail");
    let detail = kit::target(
        kit::flex_row()
            .overflow_hidden()
            .mr(M - S)
            .child(kit::target(detail, format!("{detail_name} words"))),
        detail_name,
    );
    let mut readout = kit::flex_row().items_baseline().gap(S);
    if temp > 0 {
        readout = readout.child(kit::hp::temp(temp, Type::Numeral));
    }
    readout = readout.child(kit::hp::readout(
        hp,
        max_hp,
        Type::NumeralLarge,
        Type::Numeral,
    ));
    let hp_cell = kit::v_flex()
        .w(HP_WIDTH)
        .flex_none()
        .items_end()
        .gap(XS)
        .child(readout)
        .child(kit::hp::bar(hp, max_hp, temp, px(86.0)));
    let element = ElementId::Name(SharedString::from(format!("party-member-{id}")));
    let row = Row::new(element, name)
        .height(if wide {
            MEMBER_ROW
        } else {
            MEMBER_ROW + px(16.0)
        })
        .listed(keys.listed())
        .selected(selected)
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
            kit::v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    kit::h_flex()
                        .child(div().flex_1().min_w_0().child(kit::text::one_line(
                            Type::Name,
                            c.text,
                            member_name.clone(),
                        )))
                        // End the name cell with the draft mark so no stat shifts under its heading.
                        .when(unsaved, |line| {
                            line.child(div().mr(S).child(kit::unsaved_mark("party-row-unsaved")))
                        })
                        .child(stats),
                )
                .child(detail)
                .when(!wide, |column| column.child(extra.overflow_hidden())),
        )
        .child(hp_cell.ml(-S));
    div()
        .border_b(crate::gui::theme::HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .child(row)
        .into_any_element()
}
