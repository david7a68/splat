//! The ribbon of party members, with the inventory at its right edge.
use super::Stamp;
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
use splat_party::combat_sync::{SyncState, fraction};
use splat_party::party_bar::{Glance, HpFrom, known};
use uuid::Uuid;

/// Room for all three comparisons, even in a mixed party with a menu.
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
    choices_of: Option<Stamp>,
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
    let by_hand = party.by_hand.selected.map(|id| id.to_string());
    by_hand.or_else(|| party.selected_sheet().map(str::to_owned))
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
    let bag = match (shared, compact) {
        (false, _) => Pixels::ZERO,
        (true, true) => px(84.),
        (true, false) => px(108.),
    };
    let room = (width - bag).max(px(1.));
    let chosen = selected(root);
    let glances = super::glances(root);
    let state = &mut root.pages.party.members;
    let ids = |glances: &Vec<Glance>| glances.iter().map(|g| Some(g.id.clone().into())).collect();
    let (index, _) = state.index.of_changed(&glances, ids);
    let count = index.len();
    // At either end of the strip, give the full width to whole cards.
    let page = ((room / CARD_MIN).floor() as usize).clamp(1, count.max(1));
    let step = (room / page as f32).min(px(320.));
    let spare = if compact { Pixels::ZERO } else { S };
    let height = Type::Name.line_px()
        + Type::Numeral.line_px()
        + Type::Small.line_px() * 2.
        + S
        + XS
        + spare;
    let body = height
        + if count > page {
            SCROLL_BAR_WIDTH
        } else {
            Pixels::ZERO
        };
    let changed = state.selected != chosen;
    state.selected.clone_from(&chosen);
    let (opened, menus) = (index.clone(), index.clone());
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
    // Follow a selection made elsewhere, else keep an independent keyboard cursor.
    let selected_row = chosen.as_deref().and_then(|id| index.row_of(id));
    if changed && let Some(at) = selected_row {
        keys.set_active(root, at);
    }
    let (line, whole) = keys.strip(
        ("party_members_list", "Party members"),
        root,
        (room, step),
        |root, at, window, cx| {
            let member = Member::of(root, &glances[at]);
            let focused = !member.selected
                && keys.active(root) == Some(at)
                && root.pages.party.members.keys.focused(window)
                && window.last_input_was_keyboard();
            member.card((step, height), (&keys, at), focused, window, cx)
        },
        window,
        cx,
    );
    root.pages.party.members.selected_in_view = selected_row.is_some_and(|at| whole.contains(&at));
    let inventory = shared.then(|| inventory(root, bag, body, window, cx));
    kit::h_flex()
        .w_full()
        .flex_none()
        .h(body)
        .child(div().w(room).h_full().flex_none().child(line))
        .children(inventory)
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
    let open = root.app.inventory_selected();
    let stock = &root.app.party.reader.inventory;
    let bags = stock.containers();
    let summary = match stock.count() {
        None => "D&D Beyond".to_owned(),
        Some(0) => "Empty".to_owned(),
        Some(n) => {
            let stacks = crate::design::count(n - bags, "stack", "stacks");
            let bags = crate::design::count(bags, "container", "containers");
            let words = [stacks, bags].into_iter().filter(|words| !words.is_empty());
            words.collect::<Vec<_>>().join(" · ")
        }
    };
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
        .when(open, kit::selected_look)
        .aria_toggled(open.into())
        .with_tooltip(summary.clone())
        .child(kit::icon(icons::LOOT, Type::Heading, c.muted))
        .child(kit::text(Type::Strong, c.text, label).text_center())
        .child(kit::secondary_text(summary).text_center())
        .on_click(kit::clicked(cx, |root| {
            if root.app.inventory_selected() {
                super::inventory::close(root);
            } else {
                super::inventory::open(root);
            }
        }));
    let button = kit::focus::tab_stop(button, &focus, kit::focus::Ring::Border, window, cx);
    let button = kit::named_target(button, gpui::Role::Button, label);
    kit::target(button, "id:party-shared").into_any_element()
}

/// Delete, for a member made by hand. A linked member's note belongs to the sync.
fn commands(root: &mut SplatRoot, id: Uuid) -> Vec<kit::RowCommand<SplatRoot>> {
    let by_hand = &root.app.party.by_hand;
    let unsaved = by_hand
        .dirty_for(id)
        .then_some(splat_party::members::SAVE_OR_DISCARD);
    let delete = move |root: &mut SplatRoot, _: &mut Window, cx: &mut Context<SplatRoot>| {
        root.app.party.by_hand.delete(id);
        cx.notify();
    };
    let member = by_hand.member(id).map(|_| {
        kit::RowCommand::keyed(kit::RowAction::Delete, "Delete character", delete).blocked(unsaved)
    });
    member.into_iter().collect()
}

/// What one member's card and row in the picker say, whatever the member's source.
struct Member<'a> {
    glance: &'a Glance,
    /// Class and level.
    summary: String,
    /// Where the HP comes from, during a session.
    source: Option<String>,
    conditions: Vec<String>,
    attention: Option<kit::Status>,
    guest: bool,
    /// Made by hand, in a roster that also has linked members.
    manual: bool,
    selected: bool,
    unsaved: bool,
}

impl<'a> Member<'a> {
    fn of(root: &SplatRoot, glance: &'a Glance) -> Self {
        let party = &root.app.party;
        let by_hand = glance
            .id
            .parse()
            .ok()
            .and_then(|id| party.by_hand.member(id));
        let record = party.sheet(&glance.id);
        let id = by_hand.map(|member| member.id);
        let id = id.or_else(|| Some(record?.definition.splat_id));
        let conditions = id
            .map(|id| super::conditions(root, id, record))
            .unwrap_or_default();
        let (mut attention, mut home) = (None, "the character note");
        if by_hand.is_none() {
            attention = self::attention(root, &glance.id);
            home = "D&D Beyond";
        }
        let sources = party.tonight().is_some_and(|session| session.has_fights());
        // A full sheet can be older than the HP of the sync's comparison.
        let sync = party.combat_for(&glance.id);
        if by_hand.is_none() && record.is_some() && sync.is_some_and(|sync| sync.hp_conflict()) {
            home = "the last full sheet";
            if let Some(status) = &mut attention
                && !sources
                && glance.hp_from == HpFrom::Sheet
            {
                status.word = format!("{} · HP from {home}", status.word).into();
            }
        }
        let source = match glance.hp_from {
            HpFrom::Fight => Some("the open fight"),
            HpFrom::Tonight => glance.fight_name.as_deref(),
            HpFrom::LongRest => Some("the long rest"),
            HpFrom::Sheet => None,
        };
        let known = by_hand.is_some() || record.is_some();
        let source = match source.or(sources.then_some(home)) {
            Some(_) if !known => Some("HP unavailable".to_owned()),
            source => source.map(|source| format!("HP from {source}")),
        };
        let class = splat_party_page::classes_and_level;
        let summary = match (by_hand, record) {
            (Some(member), _) => class(&member.facts.class, member.facts.level),
            (_, Some(record)) => class(
                &splat_party_page::classes(record),
                Some(record.character.level),
            ),
            _ => super::sheet::missing_sheet(party.connected()).to_owned(),
        };
        Self {
            glance,
            summary,
            source,
            conditions,
            attention,
            guest: by_hand.is_some_and(|member| member.guest),
            manual: by_hand.is_some() && !party.reader.members.is_empty(),
            selected: selected(root).as_deref() == Some(&glance.id),
            unsaved: by_hand.is_some_and(|member| party.by_hand.dirty_for(member.id)),
        }
    }

    fn picker_details(&self) -> Vec<String> {
        let mut facts = vec![self.summary.clone()];
        facts.extend(self.guest.then(|| "Guest".to_owned()));
        facts.extend(self.manual.then(|| "Made by hand".to_owned()));
        facts.extend(self.conditions.iter().cloned());
        facts
    }

    fn compare(&self) -> impl Iterator<Item = (String, &'static str, &'static str)> {
        let glance = self.glance;
        let values = [glance.perception, glance.insight, glance.spell_dc];
        let values = values.into_iter().zip(COMPARE);
        values.map(|(value, (short, whole))| (known(value), short, whole))
    }

    fn words(&self) -> String {
        let g = self.glance;
        let mut words = vec![g.name.clone()];
        words.extend(self.guest.then(|| "Guest".to_owned()));
        words.extend(self.manual.then(|| "Made by hand".to_owned()));
        words.extend(
            self.attention
                .as_ref()
                .map(|status| status.word.to_string()),
        );
        words.push(self.summary.clone());
        words.push(format!("HP {}", fraction(known(g.hp), known(g.max_hp))));
        words.extend((g.temp > 0).then(|| format!("Temp HP {}", g.temp)));
        words.push(format!("AC {}", known(g.ac)));
        let compare = self.compare();
        let compare =
            compare.filter(|(_, short, _)| *short != "DC" || g.spell_dc.is_some() || !g.by_hand);
        words.extend(compare.map(|(value, _, whole)| format!("{whole} {value}")));
        words.extend(kit::hp::word(g.hp, g.max_hp).map(|(_, state, _)| state.to_owned()));
        words.extend(self.unsaved.then(|| "Unsaved".to_owned()));
        words.extend(self.conditions.iter().cloned());
        words.extend(self.source.clone());
        words.join(" · ")
    }

    fn part(&self, part: &str) -> String {
        format!("{} {part}", self.glance.name)
    }

    fn subtitle(&self, condition: Option<&String>) -> gpui::Div {
        let c = colors();
        let line = kit::h_flex()
            .h(Type::Small.line_px())
            .gap(XS)
            .whitespace_nowrap();
        let small =
            |color, words: &SharedString| kit::text::one_line(Type::Small, color, words.clone());
        if let Some(status) = &self.attention {
            return line.child(small(status.color, &status.word));
        }
        let line = line
            .children(self.guest.then(|| kit::secondary_text("Guest").flex_none()))
            .children(
                self.manual
                    .then(|| kit::icon(icons::EDIT, Type::Small, c.muted)),
            );
        if let Some(condition) = condition {
            let words = small(c.participant.condition, &condition.clone().into()).min_w_0();
            return line.child(kit::target(words, self.part("first condition")));
        }
        // During a session the HP source takes the class line.
        let summary = self.source.as_ref().unwrap_or(&self.summary);
        line.child(small(c.muted, &summary.clone().into()).min_w_0())
    }

    /// HP, its state, the conditions that fit, and AC.
    fn health(&self, conditions: &[String], room: Pixels, window: &Window) -> gpui::Div {
        let c = colors();
        let g = self.glance;
        let measure = |words: &str| kit::measure::width(window, Type::Small, words);
        let temp = (g.temp > 0).then(|| format!("+{}", g.temp));
        let ac = format!("AC {}", known(g.ac));
        let slot = measure(&fraction("", known(g.max_hp)));
        let current = kit::hp::current_type(g.hp, g.max_hp);
        let mut space = room
            - slot
            - kit::measure::width(window, current, &known(g.hp))
            - temp
                .as_deref()
                .map_or(Pixels::ZERO, |words| measure(words) + XS)
            - measure(&ac)
            - XS * 2.;
        let hp = kit::h_flex()
            .gap(XS)
            .flex_none()
            .child(kit::hp::readout_in_slot(g.hp, g.max_hp, Type::Small, slot))
            .children(temp.map(|words| kit::text(Type::Small, c.hp.temp, words)));
        let mut line = kit::h_flex()
            .w_full()
            .gap(XS)
            .justify_between()
            .child(kit::target(hp, self.part("HP")));
        if let Some((icon, word, color)) = kit::hp::word(g.hp, g.max_hp) {
            let first = conditions.first();
            let extra = first.map_or(Pixels::ZERO, |words| measure(words) + XS);
            let small = kit::measure::icon_width(window, Type::Small, icon);
            if measure(word) + extra <= space || g.hp == Some(0) {
                line = line.child(kit::text(Type::Small, color, word).flex_none());
                space -= measure(word) + XS;
            } else if small + extra <= space {
                line = line.child(kit::icon(icon, Type::Small, color));
                space -= small + XS;
            }
        }
        if !conditions.is_empty() && space > XS {
            let words = conditions.join(" · ");
            let words = kit::text::one_line(Type::Small, c.participant.condition, words);
            line = line.child(kit::target(words.min_w_0(), self.part("conditions")));
        }
        line.child(kit::target(
            kit::secondary_text(ac).flex_none(),
            self.part("AC"),
        ))
    }

    fn card(
        &self,
        (width, height): (Pixels, Pixels),
        (keys, at): (&kit::Keys<SplatRoot>, usize),
        focused: bool,
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> AnyElement {
        let c = colors();
        let g = self.glance;
        let words = SharedString::from(self.words());
        let menu = if g.by_hand {
            kit::IconButton::SIZE
        } else {
            Pixels::ZERO
        };
        let room = (width - S * 2. - menu).max(Pixels::ZERO);
        let title = kit::list::title(g.name.clone(), self.selected, &[]).min_w_0();
        let name = kit::h_flex()
            .gap(XS)
            .child(kit::portrait(g.portrait.as_deref(), &g.name, ICON_SLOT))
            .child(kit::target(title, self.part("name")))
            .children(self.unsaved.then(|| kit::unsaved_mark("party-row-unsaved")));
        let stats = self.compare().map(|(value, word, _)| {
            let words = kit::text::one_line(Type::Small, c.text, format!("{word} {value}"));
            kit::target(words.min_w_0(), self.part(word))
        });
        // Read errors and pending changes take the first condition's line.
        let (condition, rest) = match self.conditions.split_first() {
            Some((first, rest)) if self.attention.is_none() => (Some(first), rest),
            _ => (None, self.conditions.as_slice()),
        };
        let column = kit::v_flex()
            .w_full()
            .whitespace_nowrap()
            .child(name)
            .child(self.subtitle(condition))
            .child(self.health(rest, room, window))
            .child(kit::hp::bar(g.hp, g.max_hp, g.temp, room))
            .child(kit::h_flex().w_full().justify_between().children(stats));
        let id = format!("party-member-{}", g.id);
        let button = Row::new(ElementId::Name(id.clone().into()), words.clone())
            .height(height)
            .selected(self.selected)
            .bind(keys, at, cx.weak_entity())
            .child(column);
        let edge = div()
            .absolute()
            .right_0()
            .top(XS)
            .bottom(XS)
            .w(HAIRLINE_WIDTH)
            .bg(c.hairline);
        div()
            .id(SharedString::from(format!("party-card-{}", g.id)))
            .relative()
            .with_tooltip(words.clone())
            .child(button)
            .child(edge)
            .when(focused, |row| {
                row.child(kit::tooltip::focus_tip(words, format!("{id}-words")))
            })
            .into_any_element()
    }
}

/// What the DM must know first about a linked member.
fn attention(root: &SplatRoot, id: &str) -> Option<kit::Status> {
    let c = colors();
    let party = &root.app.party;
    let record = party.sheet(id);
    let sync = party.combat_for(id);
    let state = sync.map_or(SyncState::Off, |sync| sync.state());
    let shown = |state| crate::encounter_run::view::sync_status(state);
    let stale = |word: &str| {
        let age = record.map(|r| format!(" · {}", splat_party::party::record_age(r)));
        let words = format!("{word}{}", age.unwrap_or_default());
        kit::Status::new(icons::ERROR, words, c.result.error)
    };
    let read_only = || {
        party.connected()
            && party.combat_sync()
            && record.is_some_and(|record| record.source.raw["canEdit"] == false)
    };
    if party.sheet_read_failed(id) {
        Some(stale("Read failed"))
    } else if sync.is_some_and(|sync| sync.enabled && sync.error.is_some()) {
        Some(stale(shown(SyncState::Error).word))
    } else if party.reader.conflicts.contains_key(id) {
        Some(kit::Status::new(
            icons::WARN,
            "Local edits",
            c.result.warning,
        ))
    } else {
        let state = match state {
            SyncState::Off if read_only() => SyncState::ReadOnly,
            SyncState::Off | SyncState::Matching => return None,
            state => state,
        };
        Some(kit::Status::of(&shown(state)))
    }
}

/// A direct route to a player beyond the right edge of the ribbon.
pub(super) fn jump(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    const PICKER: &str = "party-find-member";
    let glances = super::glances(root);
    let stamp = super::stamp(root);
    // The rows read current HP as they draw, without another index.
    if kit::menu::is_open(&PICKER.into(), window, cx)
        && root.pages.party.members.choices_of != Some(stamp)
    {
        let choices = ChoiceList::new(glances.iter().map(|glance| {
            let details = Member::of(root, glance).picker_details().join(" · ");
            (
                glance.id.clone(),
                format!("{} · {details}", glance.name),
                None,
            )
        }));
        root.pages.party.members.choices = choices;
        root.pages.party.members.choices_of = Some(stamp);
    }
    let wide = window.viewport_size().width >= px(1200.);
    let n = glances.len();
    let label = if wide {
        format!("Find member · {n}")
    } else {
        n.to_string()
    };
    let picker = kit::Picker::new(PICKER, "Find a party member", members(), cx)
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
        });
    kit::h_flex()
        .gap(XS)
        .child(kit::icon(icons::SEARCH, Type::Body, colors().muted))
        .child(picker)
        .into_any_element()
}

fn members() -> impl kit::PickerSource<SplatRoot, Key = String> {
    kit::picker::Indexed::new(|root: &SplatRoot| {
        // A key can land between a sync and the next draw.
        let ribbon = &root.pages.party.members;
        let stamp = ribbon
            .choices_of
            .filter(|stamp| *stamp == super::stamp(root))?;
        Some((stamp, &ribbon.choices))
    })
    .row_at(|root, at| {
        let glances = super::glances(root);
        let glance = &glances[at];
        let mut facts = Member::of(root, glance).picker_details();
        facts.push(format!(
            "{} HP",
            fraction(known(glance.hp), known(glance.max_hp))
        ));
        kit::PickerRow {
            key: glance.id.clone(),
            words: glance.name.clone().into(),
            detail: Some(kit::picker::Detail::Words(facts.join(" · ").into())),
        }
    })
}
