//! Party alone combines the sheet's attacks, spellbook and traits. Only an
//! attack supplied by the sheet can roll. Printed spell text remains readable
//! independently of a campaign's Lookup entries.
use super::*;
use crate::gui::kit::WithTooltip;
use crate::gui::kit::action_tile;
use crate::gui::theme::{FOCUS_WIDTH, HAIRLINE_WIDTH};
use crate::rolls::{Chip, plain};
use gpui::Pixels;
use splat_content::combat::Pool;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

pub(super) fn is_slot(pool: &Pool) -> bool {
    pool.kind.as_deref() == Some("spell_slot")
}

/// A small resource pool, with the remaining uses filled from the left.
pub(super) fn pips(left: i64, max: i64) -> gpui::Div {
    let c = colors();
    kit::h_flex().gap(FOCUS_WIDTH).children((0..max).map(|i| {
        div()
            .size(S)
            .rounded(HAIRLINE_WIDTH)
            .border(HAIRLINE_WIDTH)
            .border_color(if i < left { c.accent } else { c.field_border })
            .when(i < left, |pip| pip.bg(c.accent))
    }))
}

struct Attack {
    place: usize,
    chip: Chip,
    view: plain::TileView,
}

struct Spell {
    key: String,
    name: String,
    heading: Option<String>,
    display: std::sync::Arc<crate::library::reader::SpellDisplay>,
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
    filter: Option<SpellFilter>,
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
        self.matches(&entry.name) || self.matches(&entry.meta) || self.matches(entry.body.words())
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
        let mut attacks: Vec<_> = chips
            .into_iter()
            .zip(views)
            .enumerate()
            .map(|(place, ((_, chip), view))| Some(Attack { place, chip, view }))
            .collect();
        let mut levels = BTreeMap::<Option<u64>, Level>::new();
        let mut count = 0;
        for (at, entry) in super::entries(self.root, self.record, 2).iter().enumerate() {
            let SheetBody::Spell(display) = &entry.body else {
                continue;
            };
            let attack = entry.attack.and_then(|i| attacks.get_mut(i)?.take());
            let matched = entry.matching_fact(self.search);
            let shown = if let Some(filter) = self.filter {
                filter.matches(entry)
            } else {
                matched.is_some()
                    || self.entry_matches(entry)
                    || self.matches(&level_name(entry.level))
                    || attack.as_ref().is_some_and(|a| self.matches(&a.view.label))
            };
            if shown {
                count += usize::from(attack.as_ref().is_some_and(|a| a.chip.can_preview()));
                let key = self.key(&format!("spell-{at}-{:?}-{:?}", entry.name, entry.level));
                levels.entry(entry.level).or_default().spells.push(Spell {
                    heading: entry.heading(self.open(&key), matched),
                    key,
                    name: entry.name.clone(),
                    display: display.clone(),
                    attack,
                });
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
            .filter(|a| self.filter.is_none() && self.matches(&a.view.label))
            .collect();
        count += attacks.iter().filter(|a| a.chip.can_preview()).count();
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
            pips(n, pool.max)
        } else {
            kit::secondary_text(count)
        };
        kit::named_target(
            kit::v_flex()
                .items_center()
                .gap(FOCUS_WIDTH)
                .id(id(self.key(key)))
                .when(key.starts_with("pact_slots_"), |row| {
                    row.child(kit::secondary_text("Pact"))
                })
                .child(markers),
            gpui::Role::Label,
            label.clone(),
        )
        .with_tooltip(label)
        .into_any_element()
    }

    fn action(&self, attack: Attack) -> AnyElement {
        let id = id(self.key(&format!("attack-{}", attack.place)));
        if !attack.chip.can_preview() {
            // A save without a spell or damage has no action on this page.
            return kit::named_target(
                kit::v_flex()
                    .id(id)
                    .child(kit::body_text(attack.view.name))
                    .child(kit::secondary_text(attack.view.detail))
                    .children(attack.view.facts.map(kit::secondary_text)),
                gpui::Role::Label,
                attack.view.label,
            )
            .into_any_element();
        }
        action_tile::compact(
            id,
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
        if self.filter.is_some() {
            return Vec::new();
        }
        sheet_entries(self.record, page)
            .into_iter()
            .enumerate()
            .filter(|(_, row)| self.entry_matches(row))
            .map(|(i, row)| (self.key(&format!("entry-{page}-{i}-{:?}", row.name)), row))
            .collect()
    }

    fn description(&self, key: String, entry: SheetEntry, cx: &Context<SplatRoot>) -> AnyElement {
        let SheetEntry {
            name,
            meta: source,
            body,
            ..
        } = entry;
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
                v.child(div().pl(ICON_SLOT).pb(S).child(prose(None, body.words())))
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
        if count == 0 && attacks.is_empty() && entries.is_empty() && filtered {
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
                        .map(|a| tile_box().child(self.action(a))),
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
        let reveal = self.root.pages.party.reveal_spell.take();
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
        for (level, group) in levels.into_iter().chain(other.map(|v| (None, v))) {
            let label = level_name(level);
            let number = group.spells.len();
            let name = match level {
                Some(0) => format!("Cantrips {number}"),
                _ => format!("{label} spells {number}"),
            };
            let marker = kit::target(
                kit::v_flex()
                    .w(MIN_TARGET * 2.)
                    .flex_none()
                    .items_center()
                    .gap(FOCUS_WIDTH)
                    .child(kit::text(Type::Group, colors().text, label))
                    .children(group.slots),
                name,
            );
            let mut tiles = kit::flex_row().flex_wrap().gap(XS).flex_1().min_w_0();
            let mut details = Vec::new();
            if group.spells.is_empty() {
                tiles = tiles.child(kit::secondary_text("No listed spells"));
            }
            for spell in group.spells {
                if self.open(&spell.key) {
                    let align =
                        (reveal.as_ref() == Some(&spell.key)).then_some(kit::reveal::Align::Least);
                    details.push(kit::reveal::revealed(self.spell_text(&spell, cx), align));
                }
                tiles = tiles.child(self.spell_tile(spell, cx));
            }
            column = column
                .child(kit::h_flex().gap(XS).child(marker).child(tiles))
                .children(details);
        }
        Some(kit::target(column, "Party spellcasting"))
    }

    fn spell_tile(&self, spell: Spell, cx: &Context<SplatRoot>) -> gpui::Div {
        let Spell {
            key,
            name,
            heading,
            display,
            attack,
        } = spell;
        let open = self.open(&key);
        let expand = toggle_entry(key.clone(), true, cx);
        let press = move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut gpui::App| {
            expand(&!open, window, cx)
        };
        let view = if let Some(mut attack) = attack {
            attack.view.set_spell(display);
            if open || heading.is_some() {
                attack.view.facts = heading;
            }
            if attack.chip.can_preview() {
                if open {
                    attack.view = attack.view.without_spell_card();
                }
                return tile_box().child(self.action(attack)).child(
                    kit::IconButton::new(id(key), icons::LIBRARY, format!("Read {name}"))
                        .toggled(open)
                        .on_click(press),
                );
            }
            attack.view.icon = icons::SPELL;
            attack.view.tip.clear();
            attack.view
        } else {
            plain::spell_tile(&name, heading.as_deref().unwrap_or_default(), display)
        };
        tile_box().child(action_tile::compact(
            id(key),
            view,
            action_tile::Press::Disclosure {
                open,
                toggle: Rc::new(press),
            },
            &self.root.ctx,
            &RollSource::sheet(self.record),
        ))
    }

    fn spell_text(&self, spell: &Spell, cx: &Context<SplatRoot>) -> AnyElement {
        let name = &spell.name;
        let mut title =
            kit::h_flex()
                .gap(M)
                .child(kit::text(Type::Strong, colors().text, name.clone()));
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
        kit::v_flex()
            .gap(XS)
            .pl(S)
            .pb(S)
            .child(title)
            .child(
                kit::spell::compact(
                    id(format!("{}-description", spell.key)),
                    &spell.display,
                    kit::spell::Mode::Reference,
                )
                .max_w(READER_MEASURE),
            )
            .into_any_element()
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
        for (
            key,
            SheetEntry {
                name,
                meta: source,
                body,
                ..
            },
        ) in entries
        {
            let words = body.words();
            let open = self.open(&key);
            let handler = toggle(key.clone(), cx);
            let link = Link::new(id(key), name.clone())
                .small()
                .hint(words.to_owned())
                .on_click(move |_, window, cx| handler(&!open, window, cx));
            if summary {
                column = column.child(
                    kit::h_flex().gap(S).child(link).child(
                        kit::text::one_line(Type::ProseCompact, colors().text, words.to_owned())
                            .flex_1()
                            .min_w_0(),
                    ),
                );
                if open {
                    column = column.child(prose(Some(&source), words));
                }
            } else {
                links = links.child(link);
                if open {
                    opened.push(prose(Some(&format!("{name} · {source}")), words));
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

fn tile_box() -> gpui::Div {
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
) -> AnyElement {
    let sheet = Sheet {
        root,
        record,
        search: search.trim(),
        filter: SpellFilter::parse(search),
    };
    let (attacks, levels, count) = sheet.groups();
    let actions = sheet.actions(attacks, count, cx);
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
    kit::v_flex()
        .relative()
        .child(kit::markdown::select::entry(
            id(sheet.key("stat-block")),
            None,
        ))
        .child(content)
        .child(kit::markdown::select::end())
        .into_any_element()
}
