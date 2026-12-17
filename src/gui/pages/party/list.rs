//! A horizontally scrolling ribbon of party members. Inventory stays at the right edge.
use crate::design::memo::Revision;
use crate::gui::kit::{self, Row, RowIds as _, WithTooltip as _};
use crate::gui::theme::{
    HAIRLINE_WIDTH, ICON_SLOT, LIST_MEASURE, S, SCROLL_BAR_WIDTH, Type, TypeFace, XS, colors,
};
use crate::gui::{SplatRoot, icons};
use crate::matching::choices::ChoiceList;
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    Window, div, prelude::*, px,
};
use splat_party::party_bar::known;

/// Keep enough room for all three comparisons even in a mixed party with a menu.
const CARD_MIN: Pixels = px(154.);
const COMPARE: [(&str, &str); 3] = [
    ("PP", "Passive Perception"),
    ("Ins", "Passive Insight"),
    ("DC", "Spell save DC"),
];

#[derive(Default)]
pub(crate) struct Ribbon {
    keys: kit::KeyList,
    index: kit::KeptIndex,
    choices: ChoiceList<String>,
    choices_of: Option<(Roster, Revision)>,
    selected: Option<String>,
    pub(super) selected_in_view: bool,
}

impl Ribbon {
    pub(crate) fn reset(&mut self) {
        self.keys.reset();
        self.selected = None;
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        self.keys.focus(window, cx);
    }

    #[cfg(test)]
    pub(super) fn focus_handle(&mut self, cx: &gpui::App, tab_stop: bool) -> gpui::FocusHandle {
        self.keys.focus_handle(cx, tab_stop)
    }
}

fn selected(root: &SplatRoot) -> Option<String> {
    let party = &root.app.party;
    party
        .by_hand
        .selected
        .map(|id| id.to_string())
        .or_else(|| party.selected_sheet().map(str::to_owned))
}

pub(super) fn list(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let compact = width < px(900.);
    let shared = root.app.settings.campaign_session().1.is_some()
        && root.app.party.reader.local_scope().is_some();
    let bag = if !shared {
        Pixels::ZERO
    } else if compact {
        px(84.)
    } else {
        px(108.)
    };
    let room = (width - bag).max(px(1.));
    let chosen = selected(root);
    let party = &root.app.party;
    let roster = roster(root);
    let state = &mut root.pages.party.members;
    let (index, _) = state.index.made(roster, || {
        party
            .reader
            .members
            .iter()
            .map(|m| Some(SharedString::from(m.id.clone())))
            .chain(
                party
                    .by_hand
                    .members()
                    .iter()
                    .map(|m| Some(m.id.to_string().into())),
            )
            .collect()
    });
    let count = index.len();
    // At either end of the strip, give the full width to whole cards.
    let page = ((room / CARD_MIN).floor() as usize).clamp(1, count.max(1));
    let step = (room / page as f32).min(px(320.));
    let height = Type::Name.line_px()
        + Type::Numeral.line_px()
        + Type::Small.line_px() * 2.
        + S
        + XS
        + if compact { Pixels::ZERO } else { S };
    let overflow = count > page;
    let body = height
        + if overflow {
            SCROLL_BAR_WIDTH
        } else {
            Pixels::ZERO
        };
    let changed = state.selected != chosen;
    state.selected = chosen.clone();
    let opened = index.clone();
    let menus = index.clone();
    let keys = kit::Keys::new(
        count,
        page,
        |root: &mut SplatRoot| &mut root.pages.party.members.keys,
        move |root, at, _, cx| {
            if let Some(id) = opened.id(at) {
                super::open_member(root, id.to_string(), cx);
            }
        },
    )
    .start_at(chosen.clone())
    .row_menus(move |_| menus.clone(), |id| id.parse().ok(), commands);
    // A history step or a request from Session or the DM screen changes the
    // selection without clicking. Preserve an independent keyboard cursor otherwise.
    let selected_row = chosen.as_deref().and_then(|id| index.row_of(id));
    if changed && let Some(at) = selected_row {
        keys.set_active(root, at);
    }
    let (line, whole) = keys.strip(
        ("party_members_list", "Party members"),
        root,
        (room, step),
        |root, at, window, cx| {
            let data = member(root, at);
            let focused = keys.active(root) == Some(at)
                && root.pages.party.members.keys.focused(window)
                && window.last_input_was_keyboard();
            card(data, (step, height), (&keys, at), focused, window, cx)
        },
        window,
        cx,
    );
    root.pages.party.members.selected_in_view = selected_row.is_some_and(|at| whole.contains(&at));
    kit::h_flex()
        .w_full()
        .flex_none()
        .h(body)
        .child(div().w(room).h_full().flex_none().child(line))
        .when(shared, |line| {
            line.child(inventory(root, bag, body, window, cx))
        })
        .into_any_element()
}

fn inventory(
    root: &SplatRoot,
    width: Pixels,
    height: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let inventory = root.app.inventory_selected();
    let reader = &root.app.party.reader;
    let summary = reader.inventory.count().map_or_else(
        || "D&D Beyond".to_owned(),
        |n| {
            let bags = reader.inventory.containers();
            if n == 0 {
                return "Empty".to_owned();
            }
            [
                crate::design::count(n - bags, "stack", "stacks"),
                crate::design::count(bags, "container", "containers"),
            ]
            .into_iter()
            .filter(|label| !label.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
        },
    );
    let label = "Party inventory";

    let focus = kit::focus::own_stop(&"party-shared".into(), window, cx);
    let button = kit::v_flex()
        .id("party-shared")
        .w(width)
        .h(height)
        .flex_none()
        .items_center()
        .justify_center()
        .border_l(HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .cursor_pointer()
        .hover(|s| s.bg(c.hover))
        .relative()
        .when(inventory, kit::selected_look)
        .aria_toggled(inventory.into())
        .with_tooltip(summary.clone())
        .child(kit::icon(icons::LOOT, Type::Heading, c.muted))
        .child(kit::text(Type::Strong, c.text, label).text_center())
        .child(kit::secondary_text(summary).text_center())
        .on_click(kit::clicked(cx, |root| {
            if root.app.inventory_selected() {
                super::inventory::close(root)
            } else {
                super::inventory::open(root)
            }
        }));
    let button = kit::focus::tab_stop(button, &focus, kit::focus::Ring::Border, window, cx);
    kit::target(
        kit::named_target(button, gpui::Role::Button, label),
        "id:party-shared",
    )
    .into_any_element()
}

/// Resolve only the visible cards, or a member requested by the picker.
fn member(root: &SplatRoot, at: usize) -> RowData {
    let c = colors();
    let party = &root.app.party;
    let reader = &party.reader;
    let hand_selected = party.by_hand.selected;
    let unsaved = party.by_hand.unsaved();
    let selected = party.selected_sheet();
    let sources = party.tonight().is_some_and(|session| session.has_fights());
    let connected = root.app.settings.campaign_session().1.is_some();
    if let Some(member) = reader.members.get(at) {
        use splat_party::combat_sync::SyncState;
        let record = splat_party_page::most_recent_sheet(party, &member.id);
        let sync = party.combat_for(&member.id);
        let state = sync.map_or(SyncState::Off, |sync| sync.state());
        let stale = |word: &str| {
            let age = record
                .map(|r| format!(" · {}", splat_party::party::record_age(r)))
                .unwrap_or_default();
            kit::Status::new(icons::ERROR, format!("{word}{age}"), c.result.error)
        };
        let mut attention = if party.sheet_read_failed(&member.id) {
            Some(stale("Read failed"))
        } else if sync.is_some_and(|sync| sync.enabled && sync.error.is_some()) {
            Some(stale(
                crate::encounter_run::view::sync_status(SyncState::Error).word,
            ))
        } else if reader.conflicts.contains_key(&member.id) {
            Some(kit::Status::new(
                icons::WARN,
                "Local edits",
                c.result.warning,
            ))
        } else {
            match state {
                SyncState::Off
                    if connected
                        && party.combat_sync()
                        && record.is_some_and(|record| record.source.raw["canEdit"] == false) =>
                {
                    Some(kit::Status::of(&crate::encounter_run::view::sync_status(
                        SyncState::ReadOnly,
                    )))
                }
                SyncState::Matching | SyncState::Off => None,
                _ => Some(kit::Status::of(&crate::encounter_run::view::sync_status(
                    state,
                ))),
            }
        };
        let from_fights = record.and_then(|record| party.tonight_values(record));
        // A full sheet can predate the two HP values in the sync comparison.
        // Keep the fight or rest source when it supplies the roster instead.
        let hp_conflict = record.is_some() && sync.is_some_and(|s| s.hp_conflict());
        let sheet_hp = if hp_conflict {
            "the last full sheet"
        } else {
            "D&D Beyond"
        };
        if hp_conflict
            && !sources
            && from_fights.is_none()
            && let Some(status) = &mut attention
        {
            status.word = format!("{} · HP from {sheet_hp}", status.word).into();
        }
        let level = record.map(|r| r.character.level).or(member.level);
        let classes = record.map_or_else(String::new, |r| {
            r.character
                .classes
                .iter()
                .filter_map(|class| class["name"].as_str())
                .collect::<Vec<_>>()
                .join(" / ")
        });
        RowData {
            id: member.id.clone(),
            name: member.name.clone(),
            portrait: record.and_then(|record| {
                splat_party::party_sync::portrait_path(reader.local_scope()?, record)
            }),
            summary: if record.is_none() {
                super::sheet::missing_sheet(connected).to_owned()
            } else {
                splat_party_page::classes_and_level(&classes, level)
            },
            compare: splat_party_page::compare_values(record),
            source: sources.then(|| {
                record.map_or_else(
                    || "HP unavailable".to_owned(),
                    |record| {
                        let source = party
                            .hp_source(record.definition.splat_id, record.stat("max_hp"))
                            .unwrap_or(sheet_hp);
                        format!("HP from {source}")
                    },
                )
            }),
            hp: from_fights
                .map(|(hp, _)| hp)
                .or_else(|| record.map(|r| r.initial.hp)),
            max_hp: record.and_then(|r| r.stat("max_hp")),
            ac: record.and_then(|r| r.stat("armor_class")),
            temp: from_fights.map_or_else(|| record.map_or(0, |r| r.initial.temporary_hp), |v| v.1),
            conditions: record.map_or_else(Vec::new, |r| {
                super::conditions(root, r.definition.splat_id, Some(r))
            }),
            attention,
            guest: false,
            manual: false,
            selected: selected == Some(member.id.as_str()),
            unsaved: false,
        }
    } else {
        let member = &party.by_hand.members()[at - reader.members.len()];
        let facts = &member.facts;
        let from_fights = party.manual_fight_hp(member.id);
        RowData {
            id: member.id.to_string(),
            name: facts.name.clone(),
            portrait: member.portrait.clone(),
            summary: splat_party_page::classes_and_level(&facts.class, facts.level),
            source: sources.then(|| {
                let source = party
                    .hp_source(member.id, facts.max_hp)
                    .unwrap_or("the character note");
                format!("HP from {source}")
            }),
            compare: [
                known(facts.perception),
                known(facts.insight),
                "—".to_owned(),
            ],
            hp: from_fights.map(|(hp, _)| hp).or(facts.max_hp),
            max_hp: facts.max_hp,
            ac: facts.armor_class,
            temp: from_fights.map_or(0, |(_, temp)| temp),
            conditions: super::conditions(root, member.id, None),
            attention: None,
            guest: member.guest,
            manual: !reader.members.is_empty(),
            selected: hand_selected == Some(member.id),
            unsaved: unsaved == Some(splat_party::members::FormOf::Member(member.id)),
        }
    }
}

/// What member `id` offers from its row's keys and its menu: Delete, for a member made by hand,
/// with its Undo under the page (`ByHand::delete`). It waits while that member's form has
/// unsaved values. A linked member's note belongs to the sync: it has none.
fn commands(root: &mut SplatRoot, id: uuid::Uuid) -> Vec<kit::RowCommand<SplatRoot>> {
    use splat_party::members::{FormOf, SAVE_OR_DISCARD};
    let by_hand = &root.app.party.by_hand;
    let Some(member) = by_hand.member(id) else {
        return Vec::new();
    };
    let id = member.id;
    let unsaved = by_hand.unsaved() == Some(FormOf::Member(id));
    vec![
        kit::RowCommand::keyed(
            kit::RowAction::Delete,
            "Delete character",
            move |root: &mut SplatRoot, _, cx| {
                root.app.party.by_hand.delete(id);
                cx.notify();
            },
        )
        .blocked(unsaved.then_some(SAVE_OR_DISCARD)),
    ]
}

/// What one member's row shows, whatever the member's source.
struct RowData {
    /// The id `Party::choose` takes: a linked member's D&D Beyond id, or a hand-made member's.
    id: String,
    name: String,
    portrait: Option<std::path::PathBuf>,
    /// Class and level.
    summary: String,
    /// Passive Perception, passive Insight and spell DC (`COMPARE`).
    compare: [String; 3],
    source: Option<String>,
    hp: Option<i64>,
    max_hp: Option<i64>,
    ac: Option<i64>,
    temp: i64,
    conditions: Vec<String>,
    attention: Option<kit::Status>,
    guest: bool,
    /// Mark manually added members when both sources share the roster.
    manual: bool,
    selected: bool,
    /// Its form has values that are not saved (`ByHand::unsaved`).
    unsaved: bool,
}

impl RowData {
    fn picker_details(&self) -> Vec<String> {
        let mut facts = vec![self.summary.clone()];
        if self.guest {
            facts.push("Guest".to_owned())
        }
        if self.manual {
            facts.push("Made by hand".to_owned())
        }
        facts.extend(self.conditions.iter().cloned());
        facts
    }

    fn words(&self) -> String {
        let temporary = if self.temp > 0 {
            format!(" · Temp HP {}", self.temp)
        } else {
            String::new()
        };
        let mut words = format!(
            "{}{}{}{} · {} · HP {}{temporary} · AC {}",
            self.name,
            if self.guest { " · Guest" } else { "" },
            if self.manual { " · Made by hand" } else { "" },
            self.attention
                .as_ref()
                .map(|s| format!(" · {}", s.word))
                .unwrap_or_default(),
            self.summary,
            splat_party::combat_sync::fraction(known(self.hp), known(self.max_hp)),
            known(self.ac)
        );
        for (value, (short, whole)) in self.compare.iter().zip(COMPARE) {
            if short != "DC" || value != "—" || self.id.parse::<uuid::Uuid>().is_err() {
                words.push_str(&format!(" · {whole} {value}"));
            }
        }
        if let Some((_, state, _)) = kit::hp::word(self.hp, self.max_hp) {
            words.push_str(&format!(" · {state}"));
        }
        if self.unsaved {
            words.push_str(" · Unsaved")
        }
        for condition in &self.conditions {
            words.push_str(&format!(" · {condition}"))
        }
        if let Some(source) = &self.source {
            words.push_str(&format!(" · {source}"))
        }
        words
    }

    fn subtitle(&self, condition: Option<&String>) -> gpui::Div {
        let c = colors();
        let mut line = kit::h_flex()
            .h(Type::Small.line_px())
            .gap(XS)
            .whitespace_nowrap();
        if let Some(status) = &self.attention {
            return line.child(kit::text::one_line(
                Type::Small,
                status.color,
                status.word.clone(),
            ));
        }
        if self.guest {
            line = line.child(kit::secondary_text("Guest").flex_none())
        }
        if self.manual {
            line = line.child(kit::icon(icons::EDIT, Type::Small, c.muted))
        }
        if let Some(condition) = condition {
            return line.child(kit::target(
                kit::text::one_line(Type::Small, c.participant.condition, condition.clone())
                    .min_w_0(),
                format!("{} first condition", self.name),
            ));
        }
        // During a session the HP source takes the class line. The full
        // class and level stay in the card's label, tooltip and picker.
        let summary = self.source.as_ref().unwrap_or(&self.summary);
        line.child(kit::text::one_line(Type::Small, c.muted, summary.clone()).min_w_0())
    }

    fn health(&self, conditions: &[String], room: Pixels, window: &Window) -> gpui::Div {
        let c = colors();
        let temp = (self.temp > 0).then(|| format!("+{}", self.temp));
        let ac = format!("AC {}", known(self.ac));
        let slot = kit::measure::width(
            window,
            Type::Small,
            &splat_party::combat_sync::fraction("", known(self.max_hp)),
        );
        let spent =
            slot + kit::measure::width(
                window,
                kit::hp::current_type(self.hp, self.max_hp),
                &known(self.hp),
            ) + temp.as_ref().map_or(Pixels::ZERO, |s| {
                kit::measure::width(window, Type::Small, s) + XS
            }) + kit::measure::width(window, Type::Small, &ac)
                + XS * 2.;
        let hp = kit::h_flex()
            .gap(XS)
            .flex_none()
            .child(kit::hp::readout_in_slot(
                self.hp,
                self.max_hp,
                Type::Small,
                slot,
            ))
            .children(temp.map(|s| kit::text(Type::Small, c.hp.temp, s)));
        let mut line = kit::h_flex()
            .w_full()
            .gap(XS)
            .justify_between()
            .child(kit::target(hp, format!("{} HP", self.name)));
        let mut space = room - spent;
        if let Some((icon, word, color)) = kit::hp::word(self.hp, self.max_hp) {
            let need = kit::measure::width(window, Type::Small, word);
            let extra = conditions.first().map_or(Pixels::ZERO, |s| {
                kit::measure::width(window, Type::Small, s) + XS
            });
            if need + extra <= space || self.hp == Some(0) {
                line = line.child(kit::text(Type::Small, color, word).flex_none());
                space -= need + XS;
            } else {
                let need = kit::measure::icon_width(window, Type::Small, icon);
                if space >= need + extra {
                    line = line.child(kit::icon(icon, Type::Small, color));
                    space -= need + XS;
                }
            }
        }
        if !conditions.is_empty() && space > XS {
            line = line.child(kit::target(
                kit::text::one_line(Type::Small, c.participant.condition, conditions.join(" · "))
                    .min_w_0(),
                format!("{} conditions", self.name),
            ));
        }
        line.child(kit::target(
            kit::secondary_text(ac).flex_none(),
            format!("{} AC", self.name),
        ))
    }
}

fn card(
    data: RowData,
    (width, height): (Pixels, Pixels),
    (keys, at): (&kit::Keys<SplatRoot>, usize),
    focused: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let words = SharedString::from(data.words());
    let menu = if data.id.parse::<uuid::Uuid>().is_ok() {
        kit::IconButton::SIZE
    } else {
        Pixels::ZERO
    };
    let room = (width - S * 2. - menu).max(Pixels::ZERO);
    let name = kit::h_flex()
        .gap(XS)
        .child(kit::portrait(
            data.portrait.as_deref(),
            &data.name,
            ICON_SLOT,
        ))
        .child(kit::target(
            kit::list::title(data.name.clone(), data.selected, &[]).min_w_0(),
            format!("{} name", data.name),
        ))
        .when(data.unsaved, |line| {
            line.child(kit::unsaved_mark("party-row-unsaved"))
        });
    let stats =
        kit::h_flex()
            .w_full()
            .justify_between()
            .children(data.compare.iter().zip(COMPARE).map(|(value, (word, _))| {
                kit::target(
                    kit::text::one_line(Type::Small, c.text, format!("{word} {value}")).min_w_0(),
                    format!("{} {word}", data.name),
                )
            }));
    // Keep the first condition clear of HP. Read errors and pending changes take priority.
    let (condition, rest) = match data.conditions.split_first() {
        Some((first, rest)) if data.attention.is_none() => (Some(first), rest),
        _ => (None, data.conditions.as_slice()),
    };
    let column = kit::v_flex()
        .w_full()
        .whitespace_nowrap()
        .child(name)
        .child(data.subtitle(condition))
        .child(data.health(rest, room, window))
        .child(kit::hp::bar(data.hp, data.max_hp, data.temp, room))
        .child(stats);
    let element = ElementId::Name(SharedString::from(format!("party-member-{}", data.id)));
    let button = Row::new(element, words.clone())
        .height(height)
        .selected(data.selected)
        .bind(keys, at, cx.weak_entity())
        .child(column);
    let row = div()
        .id(SharedString::from(format!("party-card-{}", data.id)))
        .relative()
        .with_tooltip(words.clone())
        .child(button)
        .child(
            div()
                .absolute()
                .right_0()
                .top(XS)
                .bottom(XS)
                .w(HAIRLINE_WIDTH)
                .bg(c.hairline),
        );
    row.when(focused, |row| {
        row.child(kit::tooltip::focus_tip(
            words,
            format!("party-member-{}-words", data.id),
            gpui::Anchor::TopLeft,
        ))
    })
    .into_any_element()
}

/// A direct route to a player beyond the right edge of the ribbon.
pub(super) fn jump(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    const PICKER: &str = "party-find-member";
    let revision = choices_revision(root);
    let n = revision.0.2;
    // Index only what the picker can find, and only once it is opened.
    // The rows read current HP as they draw, without rebuilding the index.
    if kit::menu::is_open(&PICKER.into(), window, cx)
        && root.pages.party.members.choices_of != Some(revision)
    {
        root.pages.party.members.choices = ChoiceList::new((0..n).map(|at| {
            let data = member(root, at);
            let words = format!("{} · {}", data.name, data.picker_details().join(" · "));
            (data.id, words, None)
        }));
        root.pages.party.members.choices_of = Some(revision);
    }
    let wide = window.viewport_size().width >= px(1200.);
    let label = if wide {
        format!("Find member · {n}")
    } else {
        n.to_string()
    };
    kit::h_flex()
        .gap(XS)
        .child(kit::icon(icons::SEARCH, Type::Body, colors().muted))
        .child(
            kit::Picker::new(PICKER, "Find a party member", members(), cx)
                .chosen(label, selected(root))
                .width(if wide { px(154.) } else { px(54.) })
                .choices_width(LIST_MEASURE)
                .search_name("Find a character, class or condition")
                .on_pick(|root, pick, _, cx| {
                    if let kit::Pick::Row(id) = pick {
                        // Also reveal a reselected card after scrolling away.
                        root.pages.party.members.reset();
                        super::open_member(root, id, cx);
                    }
                    kit::Answer::Took
                }),
        )
        .into_any_element()
}

type Roster = (Revision, Revision, usize);

fn roster(root: &SplatRoot) -> Roster {
    let party = &root.app.party;
    let (linked, _, manual) = party.glance_revisions();
    (
        linked,
        manual,
        party.reader.members.len() + party.by_hand.members().len(),
    )
}

fn choices_revision(root: &SplatRoot) -> (Roster, Revision) {
    (roster(root), root.pages.party.fight.revision())
}

fn members() -> impl kit::PickerSource<SplatRoot, Key = String> {
    kit::picker::Indexed::new(|root: &SplatRoot| {
        // A key can land between a sync and the next draw.
        let ribbon = &root.pages.party.members;
        let revision = ribbon
            .choices_of
            .filter(|stamp| *stamp == choices_revision(root))?;
        Some((revision, &ribbon.choices))
    })
    .row_at(|root, at| {
        let data = member(root, at);
        let mut facts = data.picker_details();
        facts.push(format!(
            "{} HP",
            splat_party::combat_sync::fraction(known(data.hp), known(data.max_hp))
        ));
        kit::PickerRow {
            key: data.id,
            words: data.name.into(),
            detail: Some(kit::picker::Detail::Words(facts.join(" · ").into())),
        }
    })
}
