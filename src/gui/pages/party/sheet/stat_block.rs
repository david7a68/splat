//! Party alone combines the sheet's attacks, spellbook and traits. Only an
//! attack supplied by the sheet can roll. Printed spell text remains readable
//! independently of a campaign's Lookup entries.
use super::super::SpellReader;
use super::*;
use crate::gui::kit::WithTooltip;
use crate::gui::kit::action_tile;
use crate::gui::theme::{FOCUS_WIDTH, HAIRLINE_WIDTH};
use crate::rolls::{Chip, plain};
use gpui::Pixels;
use splat_content::combat::Pool;
use splat_party::party::Preparation;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

pub(super) fn is_slot(pool: &Pool) -> bool {
    pool.kind.as_deref() == Some("spell_slot")
}

/// A small resource pool, with the remaining uses filled from the left.
pub(super) fn pips(left: i64, max: i64, filled: gpui::Hsla) -> gpui::Div {
    let c = colors();
    kit::h_flex().gap(FOCUS_WIDTH).children((0..max).map(|i| {
        div()
            .size(S)
            .rounded(HAIRLINE_WIDTH)
            .border(HAIRLINE_WIDTH)
            .border_color(if i < left { filled } else { c.field_border })
            .when(i < left, |pip| pip.bg(filled))
    }))
}

struct Attack {
    place: usize,
    chip: Chip,
    view: plain::TileView,
}

struct Spell {
    key: String,
    entry: SheetEntry,
    attack: Option<Attack>,
}

#[derive(Default)]
struct Level {
    slots: Vec<AnyElement>,
    spells: Vec<Spell>,
}

struct Sheet<'a> {
    root: &'a SplatRoot,
    record: &'a EntitySnapshot,
    search: &'a str,
}

impl Sheet<'_> {
    fn key(&self, kind: &str) -> String {
        format!("party-{}-{kind}", self.record.definition.splat_id)
    }

    fn open(&self, key: &str) -> bool {
        self.root.pages.party.open.contains(key)
    }

    fn matches(&self, words: &str) -> bool {
        self.search.is_empty() || words.to_lowercase().contains(self.search)
    }

    fn entry_matches(&self, entry: &SheetEntry) -> bool {
        self.matches(&entry.0) || self.matches(&entry.1) || self.matches(&entry.2)
    }

    /// Allocate each roll once, before filtering. Repeated names keep their
    /// separate actions. An omitted spell does not turn into a weapon attack.
    fn groups(&self) -> (Vec<Attack>, BTreeMap<Option<u64>, Level>, usize) {
        let chips: Vec<_> = sheet_chips(self.record)
            .into_iter()
            .enumerate()
            .map(|(at, chip)| (Some(at), chip))
            .collect();
        let views = plain::roll_tiles(&self.root.ctx, &chips);
        let mut by_name = HashMap::<String, VecDeque<usize>>::new();
        let mut attacks: Vec<_> = chips
            .into_iter()
            .zip(views)
            .enumerate()
            .map(|(place, ((_, chip), view))| {
                by_name
                    .entry(view.name.to_lowercase())
                    .or_default()
                    .push_back(place);
                Some(Attack { place, chip, view })
            })
            .collect();
        let mut levels = BTreeMap::<Option<u64>, Level>::new();
        let mut count = 0;
        for (at, entry) in sheet_entries(self.record, 2).into_iter().enumerate() {
            let attack = by_name
                .get_mut(&entry.0.to_lowercase())
                .and_then(VecDeque::pop_front)
                .and_then(|i| attacks[i].take());
            let shown = Preparation::matches(self.search, entry.4).unwrap_or_else(|| {
                self.entry_matches(&entry)
                    || self.matches(&level_name(entry.3))
                    || attack.as_ref().is_some_and(|a| self.matches(&a.chip.label))
            });
            if shown {
                count += usize::from(attack.is_some());
                let key = self.key(&format!("spell-{at}-{:?}-{:?}", entry.0, entry.3));
                levels
                    .entry(entry.3)
                    .or_default()
                    .spells
                    .push(Spell { key, entry, attack });
            }
        }
        for (key, pool) in &self.record.definition.splat_resources {
            if !is_slot(pool) {
                continue;
            }
            let level = pool.level.and_then(|n| u64::try_from(n).ok());
            if self.search.is_empty() || levels.contains_key(&level) {
                levels
                    .entry(level)
                    .or_default()
                    .slots
                    .push(self.slots(key, pool));
            }
        }
        let attacks: Vec<_> = attacks
            .into_iter()
            .flatten()
            .filter(|a| {
                Preparation::matches(self.search, None).is_none() && self.matches(&a.chip.label)
            })
            .collect();
        count += attacks.len();
        (attacks, levels, count)
    }

    fn slots(&self, key: &str, pool: &Pool) -> AnyElement {
        let left = self.record.initial.resources.get(key).copied();
        let count = splat_party::combat_sync::fraction(
            left.map_or_else(|| "—".to_owned(), |n| n.to_string()),
            pool.max,
        );
        let label = format!("{} · {count} remaining", pool.name);
        // Keep unusual and unknown quantities legible without growing the column.
        let markers = if let Some(n) = left
            && (1..=5).contains(&pool.max)
            && (0..=pool.max).contains(&n)
        {
            pips(n, pool.max, colors().muted)
        } else {
            kit::secondary_text(count)
        };
        kit::named_target(
            kit::h_flex()
                .gap(XS)
                .id(id(self.key(key)))
                .when(key.starts_with("pact_slots_"), |row| {
                    row.child(kit::secondary_text("Pact"))
                })
                .child(markers)
                .when(left == Some(0) && pool.max > 0, |row| {
                    row.child(kit::secondary_text("No slots left"))
                }),
            gpui::Role::Label,
            label.clone(),
        )
        .with_tooltip(label)
        .into_any_element()
    }

    fn roll(&self, attack: Attack) -> AnyElement {
        action_tile::compact(
            id(self.key(&format!("attack-{}", attack.place))),
            attack.view,
            action_tile::Press::Roll {
                link: attack.chip.link,
                occurrence: attack.chip.spell_occurrence,
            },
            &self.root.ctx,
            &RollSource::sheet(self.record),
        )
    }

    /// Character actions and traits keep the full description and the source
    /// together. A filter numbers identical entries before it hides any of them.
    fn entries(&self, page: usize) -> Vec<(String, SheetEntry)> {
        if Preparation::matches(self.search, None).is_some() {
            return Vec::new();
        }
        sheet_entries(self.record, page)
            .into_iter()
            .enumerate()
            .filter(|(_, row)| self.entry_matches(row))
            .map(|(i, row)| (self.key(&format!("entry-{page}-{i}-{:?}", row.0)), row))
            .collect()
    }

    fn description(&self, key: String, entry: SheetEntry, cx: &Context<SplatRoot>) -> AnyElement {
        let (name, source, description, ..) = entry;
        let open = self.open(&key);
        let words = if source.is_empty() {
            name.clone()
        } else {
            format!("{name} · {source}")
        };
        let row = FoldHeading::new(id(key.clone()), words, open)
            .child(kit::body_text(name).flex_1().min_w_0())
            .child(kit::secondary_text(source).min_w_0())
            .on_toggle(toggle(key, cx));
        kit::v_flex()
            .child(row)
            .when(open, |v| {
                v.child(div().pl(ICON_SLOT).pb(S).child(prose(None, &description)))
            })
            .into_any_element()
    }

    fn actions(
        &self,
        attacks: Vec<Attack>,
        count: usize,
        cx: &Context<SplatRoot>,
    ) -> Option<gpui::Div> {
        let entries = self.entries(1);
        let filtered = !self.search.is_empty();
        if count == 0 && entries.is_empty() && filtered {
            return None;
        }
        let key = self.key("actions");
        let open = self.open(&key);
        let mut header = title("Actions").child(count_label("Attacks", count));
        if filtered {
            header = header.child(count_label("Action descriptions", entries.len()));
        } else if !entries.is_empty() {
            header = header.child(
                FoldHeading::new(
                    id(key.clone()),
                    format!("Action descriptions {}", entries.len()),
                    open,
                )
                .on_toggle(toggle(key, cx))
                .child(kit::text(
                    Type::Small,
                    colors().accent,
                    crate::design::count(entries.len(), "character action", "character actions"),
                )),
            );
        }
        let mut column = kit::v_flex().gap(XS).child(header);
        if !attacks.is_empty() {
            column = column.child(
                kit::flex_row().flex_wrap().gap(XS).children(
                    attacks
                        .into_iter()
                        .map(|a| attack_box().child(self.roll(a))),
                ),
            );
        }
        if filtered || open {
            column = column.children(
                entries
                    .into_iter()
                    .map(|(k, row)| self.description(k, row, cx)),
            );
        }
        if !filtered {
            let common = [
                "Dash",
                "Disengage",
                "Dodge",
                "Help",
                "Hide",
                "Ready",
                "Search",
            ];
            column = column.child(kit::wrapping_row().gap_x(M).children(common.map(|name| {
                Link::new(id(self.key(name)), name)
                    .name(format!("Look up {name}"))
                    .small()
                    .hint(format!("Find {name} in Lookup"))
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.notes_give_way();
                        root.app.lookup.open_words(name);
                    }))
            })));
        }
        Some(kit::target(column, "Party actions"))
    }

    fn filters(&self, cx: &Context<SplatRoot>) -> kit::MenuButton {
        let trigger = Link::new(id(self.key("filter")), "Filters")
            .small()
            .name("Filter spells");
        let mut menu = kit::MenuButton::link(id(self.key("filter-menu")), trigger);
        for words in [
            "Prepared",
            "Always prepared",
            "Not prepared",
            "Preparation unknown",
            "Ritual",
            "Concentration",
        ] {
            let item = kit::MenuItem::new(words).on_click(kit::clicked(cx, move |root| {
                root.pages.party.search = words.to_owned()
            }));
            menu = menu.item(if words == "Prepared" {
                item.detail("Includes always prepared spells. Cantrips need no preparation.")
            } else {
                item
            });
        }
        menu
    }

    fn casting(
        &self,
        mut levels: BTreeMap<Option<u64>, Level>,
        cx: &Context<SplatRoot>,
    ) -> Option<gpui::Div> {
        let filtered = !self.search.is_empty();
        let casting = &self.record.character.casting;
        let bonuses = ["spellAttacks", "saveDcs", "modifiers"]
            .iter()
            .any(|k| !array(&casting[*k]).is_empty());
        if levels.is_empty() && (filtered || !bonuses) {
            return None;
        }
        let key = self.key("bonuses");
        let open = self.open(&key);
        let mut header = title("Spellcasting");
        if !filtered {
            let text = match array(&casting["spellAttacks"]) {
                [one] if let Some(bonus) = one["value"].as_i64() => {
                    format!("Spell attack {}", crate::design::signed(bonus))
                }
                _ => "Casting details".to_owned(),
            };
            header = header
                .child(
                    FoldHeading::new(id(key.clone()), "Casting details", open)
                        .on_toggle(toggle(key, cx))
                        .child(kit::text(Type::Small, colors().accent, text)),
                )
                .child(self.filters(cx));
        }
        let mut column = kit::v_flex().gap(XS).child(header);
        if open && !filtered {
            column = column.child(casting_facts(self.record));
        }
        let other = levels.remove(&None);
        let groups = levels.into_iter().chain(other.map(|v| (None, v)));
        let mut list = kit::v_flex().gap(L);
        for (level, group) in groups {
            let label = level_name(level);
            let number = group.spells.len();
            let name = match level {
                Some(0) => format!("Cantrips {number}"),
                _ => format!("{label} spells {number}"),
            };
            let marker = kit::target(
                kit::wrapping_row()
                    .gap_x(S)
                    .child(kit::text(Type::Heading, colors().text, label))
                    .children(group.slots),
                name,
            );
            let mut tiles = kit::flex_row().flex_wrap().gap(XS);
            if group.spells.is_empty() {
                tiles = tiles.child(kit::secondary_text("No listed spells"));
            }
            tiles = tiles.children(
                group
                    .spells
                    .into_iter()
                    .map(|spell| self.spell_tile(spell, cx)),
            );
            list = list.child(kit::v_flex().gap(XS).child(marker).child(tiles));
        }
        Some(kit::target(column.child(list), "Party spellcasting"))
    }

    fn reader_for(&self, spell: &Spell) -> Option<&SpellReader> {
        self.root
            .pages
            .party
            .spell
            .get(&self.record.definition.splat_id)
            .filter(|reader| reader.key == spell.key)
    }

    fn spell_tile(&self, spell: Spell, cx: &Context<SplatRoot>) -> gpui::Div {
        let reader = self.reader_for(&spell);
        let open = reader.is_some();
        let reveal = reader.is_some_and(|reader| reader.reveal.take());
        let owner = self.record.definition.splat_id;
        let Spell {
            key,
            entry: (name, meta, desc, ..),
            attack,
        } = spell;
        let range = attack.as_ref().and_then(|a| a.view.facts.as_deref());
        let facts = compact_facts(&meta, range);
        let mut view = plain::spell_tile(&name, &facts, &desc);
        if !meta.is_empty() {
            view.tip.insert(0, meta);
        }
        let roll = attack.map(|attack| action_tile::SpellRoll {
            view: attack.view,
            link: attack.chip.link,
            occurrence: attack.chip.spell_occurrence,
            ctx: &self.root.ctx,
            source: RollSource::sheet(self.record),
        });
        action_tile::spell(
            id(key.clone()),
            view,
            open,
            kit::clicked(cx, move |root| {
                if open {
                    root.pages.party.spell.remove(&owner);
                } else {
                    root.pages.party.spell.insert(
                        owner,
                        SpellReader {
                            key: key.clone(),
                            reveal: true.into(),
                        },
                    );
                }
            }),
            roll,
        )
        .when(reveal, |tile| {
            tile.child(kit::reveal::reveal(kit::reveal::Align::Least))
        })
    }

    fn spell_text(&self, spell: &Spell, cx: &Context<SplatRoot>) -> AnyElement {
        let (name, meta, desc, level, ..) = &spell.entry;
        let owner = self.record.definition.splat_id;
        let level = if *level == Some(0) {
            "Cantrip".to_owned()
        } else {
            level_name(*level)
        };
        let mut title = action_tile::spell_heading(name.clone(), level);
        // Only an unambiguous spell can supply printed rules. The imported
        // description remains available even for custom and duplicate names.
        if let Some(index) = self.root.app.lookup.index() {
            let to = index.bold_name(name);
            if let Some(at) = to.object().and_then(|id| index.position(id))
                && index.items[at].entry.kind == "spell"
            {
                title = title.child(
                    Link::object(
                        id(format!("{}-lookup", spell.key)),
                        "Read in Lookup",
                        Some(to.clone()),
                    )
                    .small()
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.notes_give_way();
                        root.app.lookup.open_destination(&to);
                    })),
                );
            }
        }
        let close = Link::new(id(format!("{}-close", spell.key)), "Close")
            .name("Close spell")
            .small()
            .on_click(kit::clicked(cx, move |root| {
                root.pages.party.spell.remove(&owner);
            }));
        let words = kit::v_flex()
            .gap(XS)
            .child(kit::markdown::select::entry(
                id(format!("{}-text", spell.key)),
                None,
            ))
            .when(!meta.is_empty(), |v| {
                v.child(kit::secondary_text(meta.clone()).max_w(READER_MEASURE))
            })
            .child(prose(None, desc))
            .child(kit::markdown::select::end());
        let reader = action_tile::spell_reader(
            id(format!("{}-reader", spell.key)),
            title.child(close),
            words,
        )
        .max_h(gpui::relative(0.4));
        kit::target(reader, "Spell reader").into_any_element()
    }

    fn traits(&self, room: Pixels, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
        let entries = self.entries(4);
        if entries.is_empty() {
            return None;
        }
        let summary = room >= READER_MEASURE && entries.len() <= 8;
        let mut column = kit::v_flex().child(title("Traits"));
        let mut links = kit::wrapping_row().gap_x(M);
        let mut opened = Vec::new();
        for (key, (name, source, words, ..)) in entries {
            let open = self.open(&key);
            let handler = toggle(key.clone(), cx);
            let link = Link::new(id(key), name.clone())
                .small()
                .hint(words.clone())
                .on_click(move |_, window, cx| handler(&!open, window, cx));
            if summary {
                column = column.child(
                    kit::h_flex().gap(S).child(link).child(
                        kit::text::one_line(Type::ProseCompact, colors().text, words.clone())
                            .flex_1()
                            .min_w_0(),
                    ),
                );
                if open {
                    column = column.child(prose(Some(&source), &words));
                }
            } else {
                links = links.child(link);
                if open {
                    opened.push(prose(Some(&format!("{name} · {source}")), &words));
                }
            }
        }
        Some(column.when(!summary, |v| v.child(links).children(opened)))
    }

    /// Leave weapons with their attacks. Equipment keeps the full list, coins
    /// and attunement even when the item has no imported description.
    fn equipped(&self, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
        if !self.search.is_empty() {
            return None;
        }
        let weapons: HashSet<_> = self
            .record
            .character
            .attacks
            .iter()
            .filter_map(|a| a["name"].as_str())
            .collect();
        let mut links = kit::wrapping_row()
            .gap_x(M)
            .child(kit::secondary_text("Equipped"));
        let mut selected = Vec::new();
        let mut shown = false;
        for item in self
            .record
            .inventory
            .iter()
            .filter(|g| g.equipped && !weapons.contains(g.name.as_str()))
        {
            shown = true;
            let label = item.name.clone();
            let key = self.key(&format!("equipped-{}", item.id));
            let open = self.open(&key);
            if open {
                let words = item.definition["description"]
                    .as_str()
                    .or_else(|| item.definition["snippet"].as_str())
                    .map(splat::character::description_text)
                    .unwrap_or_else(|| "No description supplied.".to_owned());
                selected.push(prose(Some(&label), &words));
            }
            let handler = toggle(key.clone(), cx);
            links = links.child(
                Link::new(id(key), label.clone())
                    .name(format!("Equipped {label}"))
                    .small()
                    .on_click(move |_, window, cx| handler(&!open, window, cx)),
            );
        }
        shown.then(|| kit::v_flex().child(links).children(selected))
    }
}

/// Keep the printed labels in the reader, search and hover text. The tile
/// puts casting time beside range and leaves printed damage to the reader.
fn compact_facts(meta: &str, attack_range: Option<&str>) -> String {
    let mut facts = Vec::new();
    let mut flags = Vec::new();
    let mut range = attack_range.map(|s| s.strip_prefix("Range ").unwrap_or(s));
    let mut casting = None;
    for fact in meta.split(" · ").filter(|s| !s.is_empty()) {
        if let Some(value) = fact.strip_prefix("Range: ") {
            range = Some(value);
        } else if let Some(value) = fact.strip_prefix("Casting time: ") {
            casting = Some(match value {
                "1 action" => "Action".to_owned(),
                "1 bonus action" => "Bonus action".to_owned(),
                "1 reaction" => "Reaction".to_owned(),
                _ => value.replace(" minute", " min").replace(" hour", " hr"),
            });
        } else if matches!(fact, "Ritual" | "Concentration") {
            flags.push(fact);
        } else if !fact.starts_with("Printed damage: ") {
            facts.push(fact);
        }
    }
    facts.extend(range);
    facts.extend(casting.as_deref());
    facts.extend(flags);
    facts.join(" · ")
}

fn attack_box() -> gpui::Div {
    kit::flex_row()
        .flex_grow(1.)
        .flex_basis(px(135.))
        .min_w_0()
        .max_w(READER_MEASURE)
}

fn title(name: &'static str) -> gpui::Div {
    kit::wrapping_row()
        .gap_x(S)
        .min_h(MIN_TARGET)
        .child(kit::text::stat_heading(name).flex_grow(1.))
}

fn count_label(title: &'static str, count: usize) -> gpui::Div {
    if count == 0 {
        kit::text::group_label(format!("{title} 0"), 0)
    } else {
        kit::text::group_label(title, count)
    }
}

fn level_name(level: Option<u64>) -> String {
    match level {
        Some(0) => "Cantrips".to_owned(),
        Some(n) => format!("Level {n}"),
        None => "Other".to_owned(),
    }
}

pub(super) fn body(
    root: &SplatRoot,
    record: &EntitySnapshot,
    search: &str,
    room: Pixels,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<AnyElement>) {
    let sheet = Sheet {
        root,
        record,
        search: search.trim(),
    };
    let (attacks, levels, count) = sheet.groups();
    let actions = sheet.actions(attacks, count, cx);
    let reader = levels
        .values()
        .flat_map(|level| &level.spells)
        .find(|spell| sheet.reader_for(spell).is_some())
        .map(|spell| sheet.spell_text(spell, cx));
    let casting = sheet.casting(levels, cx);
    let traits = sheet.traits(room, cx);
    let equipped = sheet.equipped(cx);
    let mut content = kit::v_flex().gap(S);
    if room >= LIST_MEASURE && casting.is_some() && actions.is_some() {
        let left = kit::v_flex()
            .flex_1()
            .min_w_0()
            .gap(S)
            .children(actions)
            .children(traits)
            .children(equipped);
        content = content.child(
            kit::flex_row()
                .gap(L)
                .child(kit::target(left, "Actions beside Spellcasting"))
                .child(
                    div()
                        .flex_grow(1.35)
                        .flex_basis(px(0.))
                        .min_w_0()
                        .children(casting),
                ),
        );
    } else if actions.is_none() && casting.is_none() && traits.is_none() {
        content = content.child(kit::secondary_text(crate::design::no_matches(
            "actions, spells or traits",
        )));
    } else {
        content = content
            .children(actions)
            .children(casting)
            .children(traits)
            .children(equipped);
    }
    let body = kit::v_flex()
        .relative()
        .child(kit::markdown::select::entry(
            id(sheet.key("stat-block")),
            None,
        ))
        .child(content)
        .child(kit::markdown::select::end())
        .into_any_element();
    (body, reader)
}
