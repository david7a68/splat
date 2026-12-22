//! The sheet's attacks, spellbook and traits on one page. Only an attack that the sheet
//! supplies can roll. Printed spell text needs no Lookup entry.
use super::*;
use crate::gui::kit::WithTooltip;
use crate::gui::kit::action_tile;
use crate::gui::theme::FOCUS_WIDTH;
use crate::rolls::{Chip, plain};
use std::collections::{BTreeMap, HashSet};

pub(super) fn is_slot(pool: &Pool) -> bool {
    pool.kind.as_deref() == Some("spell_slot")
}

/// A small pool, with the remaining uses filled from the left.
pub(super) fn pips(left: i64, max: i64, filled: gpui::Hsla) -> gpui::Div {
    let empty = colors().field_border;
    kit::h_flex().gap(FOCUS_WIDTH).children((0..max).map(|i| {
        div()
            .size(S)
            .rounded(HAIRLINE_WIDTH)
            .border(HAIRLINE_WIDTH)
            .border_color(if i < left { filled } else { empty })
            .when(i < left, |pip| pip.bg(filled))
    }))
}

struct Attack {
    place: usize,
    chip: Chip,
    view: plain::TileView,
}

struct Spell<'a> {
    key: String,
    facts: String,
    entry: &'a SheetEntry,
    display: Arc<crate::library::reader::SpellDisplay>,
    attack: Option<Attack>,
}

#[derive(Default)]
struct Level<'a> {
    slots: Vec<AnyElement>,
    spells: Vec<Spell<'a>>,
}

type Levels<'a> = BTreeMap<Option<u64>, Level<'a>>;

struct Sheet<'a> {
    root: &'a SplatRoot,
    record: &'a EntitySnapshot,
    place: &'a str,
    /// Lowercase.
    search: String,
    filter: Option<SpellFilter>,
    run: bool,
}

impl<'a> Sheet<'a> {
    fn new(root: &'a SplatRoot, record: &'a EntitySnapshot, place: &'a str, run: bool) -> Self {
        let (words, filter) = query(searched(root, place).unwrap_or_default());
        let search = words.to_lowercase();
        Self {
            root,
            record,
            place,
            search,
            filter,
            run,
        }
    }

    fn key(&self, kind: &str) -> String {
        format!("party-{}-{kind}", self.record.definition.splat_id)
    }

    fn open(&self, key: &str) -> bool {
        self.root.pages.party.open.contains(key)
    }

    fn filtered(&self) -> bool {
        !self.search.is_empty() || self.filter.is_some()
    }

    fn matches(&self, words: &str) -> bool {
        self.search.is_empty() || words.to_lowercase().contains(&self.search)
    }

    fn entry_matches(&self, entry: &SheetEntry) -> bool {
        self.matches(&entry.name) || self.matches(&entry.meta) || self.matches(entry.body.words())
    }

    /// Each roll goes to one place, before the filter: a spell keeps its attack, and a hidden
    /// spell does not turn into a weapon attack.
    fn groups<'e>(&self, spells: &'e [SheetEntry]) -> (Vec<Attack>, Levels<'e>) {
        let chips = sheet_chips(self.record).into_iter().enumerate();
        let chips: Vec<_> = chips.map(|(at, chip)| (Some(at), chip)).collect();
        let views = plain::roll_tiles(&self.root.ctx, &chips);
        let attacks = chips.into_iter().zip(views).enumerate();
        let mut attacks: Vec<_> = attacks
            .map(|(place, ((_, chip), view))| Some(Attack { place, chip, view }))
            .collect();
        let mut levels = Levels::new();
        for (at, entry) in spells.iter().enumerate() {
            let SheetBody::Spell(display) = &entry.body else {
                continue;
            };
            let attack = entry.attack.and_then(|i| attacks.get_mut(i)?.take());
            let matched = entry.matching_fact(&self.search);
            let found = matched.is_some()
                || self.entry_matches(entry)
                || self.matches(&level_name(entry.level))
                || attack.as_ref().is_some_and(|a| self.matches(&a.view.label));
            if found && self.filter.is_none_or(|filter| filter.matches(entry)) {
                levels.entry(entry.level).or_default().spells.push(Spell {
                    key: self.key(&format!("spell-{at}-{:?}-{:?}", entry.name, entry.level)),
                    facts: compact_facts(entry, display, matched),
                    entry,
                    display: display.clone(),
                    attack,
                });
            }
        }
        for (key, pool) in &self.record.definition.splat_resources {
            let level = pool.level.and_then(|n| u64::try_from(n).ok());
            if is_slot(pool) && (!self.filtered() || levels.contains_key(&level)) {
                let slots = self.slots(key, pool);
                levels.entry(level).or_default().slots.push(slots);
            }
        }
        let attacks = attacks.into_iter().flatten();
        let attacks = attacks.filter(|a| self.filter.is_none() && self.matches(&a.view.label));
        (attacks.collect(), levels)
    }

    fn slots(&self, key: &str, pool: &Pool) -> AnyElement {
        let left = self.record.initial.resources.get(key).copied();
        let label = format!("{} · {}", pool.name, uses_left(self.record, key, pool));
        // An unusual or unknown count shows as words.
        let marks = left.filter(|n| (1..=5).contains(&pool.max) && (0..=pool.max).contains(n));
        let marks = marks.map_or_else(
            || kit::secondary_text(fraction(known(left), pool.max)),
            |left| pips(left, pool.max, colors().muted),
        );
        let pact = key
            .starts_with("pact_slots_")
            .then(|| kit::secondary_text("Pact"));
        let none = left == Some(0) && pool.max > 0;
        let row = kit::h_flex()
            .gap(XS)
            .id(id(self.key(key)))
            .children(pact)
            .child(marks)
            .children(none.then(|| kit::secondary_text("No slots left")));
        let row = kit::named_target(row, gpui::Role::Label, label.clone());
        row.with_tooltip(label).into_any_element()
    }

    fn attack(&self, attack: Attack) -> AnyElement {
        let id = id(self.key(&format!("attack-{}", attack.place)));
        let (chip, view) = (attack.chip, attack.view);
        if chip.can_preview() {
            let press = action_tile::Press {
                link: chip.link,
                occurrence: chip.spell_occurrence,
            };
            let source = RollSource::sheet(self.record);
            return action_tile::compact(id, view, press, &self.root.ctx, &source);
        }
        // A save without a spell or damage has no roll on this page.
        let words = kit::v_flex()
            .id(id)
            .child(kit::body_text(view.name))
            .child(kit::secondary_text(view.detail))
            .children(view.facts.map(kit::secondary_text));
        kit::named_target(words, gpui::Role::Label, view.label).into_any_element()
    }

    fn entries(&self, page: usize) -> Vec<(String, SheetEntry)> {
        if self.filter.is_some() {
            return Vec::new();
        }
        // Number the entries before the filter hides any of them.
        let entries = sheet_entries(self.record, page).into_iter().enumerate();
        let entries = entries.filter(|(_, entry)| self.entry_matches(entry));
        let key = |(at, entry): (usize, SheetEntry)| {
            (
                self.key(&format!("entry-{page}-{at}-{:?}", entry.name)),
                entry,
            )
        };
        entries.map(key).collect()
    }

    fn actions(
        &self,
        attacks: Vec<Attack>,
        spells: usize,
        cx: &Context<SplatRoot>,
    ) -> Option<gpui::Div> {
        let count = spells + attacks.iter().filter(|a| a.chip.can_preview()).count();
        let entries = self.entries(1);
        let filtered = self.filtered();
        if filtered && count == 0 && attacks.is_empty() && entries.is_empty() {
            return None;
        }
        let key = self.key("actions");
        let open = self.open(&key);
        let under = format!("{spells} under Spellcasting");
        let mut header = title("Actions")
            .child(count_label("Attacks", count))
            .children((spells > 0).then(|| kit::secondary_text(under)));
        if filtered {
            header = header.child(count_label("Action descriptions", entries.len()));
        } else if !entries.is_empty() {
            let words = format!("Action descriptions {}", entries.len());
            let shown =
                crate::design::count(entries.len(), "character action", "character actions");
            let fold = FoldHeading::new(id(key.clone()), words, open)
                .on_toggle(toggle(key, cx))
                .child(kit::text(Type::Small, colors().accent, shown));
            header = header.child(fold);
        }
        let tiles = attacks.into_iter().map(|attack| {
            kit::flex_row()
                .flex_grow(1.)
                .flex_basis(px(135.))
                .min_w_0()
                .max_w(READER_MEASURE)
                .child(self.attack(attack))
        });
        let tiles: Vec<_> = tiles.collect();
        let tiles =
            (!tiles.is_empty()).then(|| kit::flex_row().flex_wrap().gap(XS).children(tiles));
        let entries = entries.into_iter().filter(|_| filtered || open);
        let descriptions = entries.map(|(key, entry)| entry_row(self.root, key, &entry, cx));
        let column = kit::v_flex()
            .gap(XS)
            .child(header)
            .children(tiles)
            .children(descriptions)
            .children((!filtered).then(|| self.common_actions(cx)));
        Some(kit::target(column, "Party actions"))
    }

    fn common_actions(&self, cx: &Context<SplatRoot>) -> gpui::Div {
        let names = [
            "Dash",
            "Disengage",
            "Dodge",
            "Help",
            "Hide",
            "Ready",
            "Search",
        ];
        kit::wrapping_row().gap_x(M).children(names.map(|name| {
            Link::new(id(self.key(name)), name)
                .name(format!("Look up {name}"))
                .small()
                .hint(format!("Find {name} in Lookup"))
                .on_click(kit::clicked(cx, move |root| {
                    root.app.notes_give_way();
                    root.app.lookup.open_words(name);
                }))
        }))
    }

    /// The spell levels, and the open spell's text.
    fn casting(
        &self,
        mut levels: Levels,
        cx: &Context<SplatRoot>,
    ) -> Option<(gpui::Div, Option<AnyElement>)> {
        let casting = &self.record.character.casting;
        let facts = ["spellAttacks", "saveDcs", "modifiers"];
        let casts = facts.iter().any(|key| !array(&casting[*key]).is_empty());
        if levels.is_empty() && (self.filtered() || !casts) {
            return None;
        }
        let key = self.key("bonuses");
        let open = self.open(&key) && !self.filtered();
        let mut header = title("Spellcasting");
        if !self.filtered() {
            let bonus = match array(&casting["spellAttacks"]) {
                [one] => one["value"].as_i64(),
                _ => None,
            };
            let words = bonus.map(|bonus| format!("Spell attack {}", crate::design::signed(bonus)));
            let words = words.unwrap_or_else(|| "Casting details".to_owned());
            let fold = FoldHeading::new(id(key.clone()), "Casting details", open)
                .on_toggle(toggle(key, cx))
                .child(kit::text(Type::Small, colors().accent, words));
            // With the filter field open, the menu stands beside it.
            let closed = !self.run && searched(self.root, self.place).is_none();
            let filters = closed.then(|| spell_filters(self.root, self.place, cx));
            header = header.child(fold).children(filters);
        }
        let mut list = kit::v_flex().gap(L);
        let mut reader = None;
        let selected = self
            .root
            .pages
            .party
            .spell
            .get(&self.record.definition.splat_id);
        let other = levels.remove(&None);
        for (level, group) in levels.into_iter().chain(other.map(|other| (None, other))) {
            let label = level_name(level);
            let spells = if level == Some(0) { "" } else { " spells" };
            let name = format!("{label}{spells} {}", group.spells.len());
            let marker = kit::wrapping_row()
                .gap_x(S)
                .child(kit::text(Type::Heading, colors().text, label))
                .children(group.slots);
            let none = group.spells.is_empty();
            let mut text = None;
            let tiles = group.spells.into_iter().map(|spell| {
                let open = selected == Some(&spell.key);
                if open {
                    text = Some(self.spell_text(&spell, cx));
                }
                self.spell_tile(spell, open, cx)
            });
            let tiles = kit::flex_row().flex_wrap().gap(XS).children(tiles);
            if !self.run {
                reader = reader.or(text.take());
            }
            let tiles = tiles.children(none.then(|| kit::secondary_text("No listed spells")));
            let marker = kit::target(marker, name);
            let group = kit::v_flex().gap(XS).child(marker).child(tiles);
            list = list.child(group.children(text));
        }
        let column = kit::v_flex()
            .gap(XS)
            .child(header)
            .children(open.then(|| casting_facts(self.record)))
            .child(list);
        Some((kit::target(column, "Party spellcasting"), reader))
    }

    fn spell_tile(&self, spell: Spell, open: bool, cx: &Context<SplatRoot>) -> gpui::Div {
        let owner = self.record.definition.splat_id;
        let Spell { key, facts, .. } = spell;
        let name = &spell.entry.name;
        let mut view = plain::spell_tile(name, &facts, spell.display);
        let roll = spell.attack.and_then(|attack| {
            let (chip, tile) = (attack.chip, attack.view);
            if chip.can_preview() && !self.run {
                return Some(action_tile::SpellRoll {
                    view: tile,
                    link: chip.link,
                    occurrence: chip.spell_occurrence,
                    ctx: &self.root.ctx,
                    source: RollSource::sheet(self.record),
                });
            }
            let numbers = tile.plain_detail();
            let parts = [numbers.as_str(), &facts]
                .into_iter()
                .filter(|part| !part.is_empty());
            view.detail = parts.collect::<Vec<_>>().join(" · ");
            view.label = format!("{name} · {}", view.detail);
            if let plain::Rules::Spell { numbers: roll, .. } = &mut view.rules {
                *roll = Some(numbers);
            }
            None
        });
        let reveal = open && self.root.pages.party.reveals(&key);
        let show = {
            let key = key.clone();
            move |root: &mut SplatRoot| {
                let state = &mut root.pages.party;
                if open {
                    state.spell.remove(&owner);
                } else {
                    state.spell.insert(owner, key.clone());
                    // The reader shortens the grid: show the tile once, then let the DM scroll.
                    state.reveal.set(Some(key.clone()));
                }
            }
        };
        action_tile::spell(id(key), view, open, kit::clicked(cx, show), roll)
            .children(reveal.then(|| kit::reveal::reveal(kit::reveal::Align::Least)))
    }

    fn spell_text(&self, spell: &Spell, cx: &Context<SplatRoot>) -> AnyElement {
        let name = &spell.entry.name;
        let owner = self.record.definition.splat_id;
        let part = |part: &str| id(format!("{}-{part}", spell.key));
        let level = match spell.entry.level {
            Some(0) => "Cantrip".to_owned(),
            level => level_name(level),
        };
        // Only a name that means one spell can supply printed rules.
        let lookup = self.root.app.lookup.index().and_then(|index| {
            let to = index.bold_name(name);
            let at = to.object().and_then(|id| index.position(id))?;
            (index.items[at].entry.kind == "spell").then(|| to.clone())
        });
        let lookup = lookup.map(|to| {
            Link::object(part("lookup"), "Read in Lookup", Some(to.clone()))
                .small()
                .on_click(kit::clicked(cx, move |root| {
                    root.app.notes_give_way();
                    root.app.lookup.open_destination(&to);
                }))
        });
        let close = Link::new(part("close"), "Close")
            .name("Close spell")
            .small()
            .on_click(kit::clicked(cx, move |root| {
                root.pages.party.spell.remove(&owner);
            }));
        let mode = kit::spell::Mode::Reference;
        let text = kit::spell::compact(part("description"), &spell.display, mode);
        let words = kit::v_flex()
            .gap(XS)
            .child(kit::markdown::select::entry(part("text"), None))
            .child(text.max_w(READER_MEASURE))
            .child(kit::markdown::select::end());
        let title = action_tile::spell_heading(name.clone(), level)
            .children(lookup)
            .child(close);
        let reader = action_tile::spell_reader(part("reader"), title, words);
        kit::target(reader.max_h(gpui::relative(0.4)), "Spell reader").into_any_element()
    }

    /// A link that opens its words below.
    fn fold_link(&self, key: String, name: &str, cx: &Context<SplatRoot>) -> Link {
        let open = self.open(&key);
        let show = toggle(key.clone(), cx);
        let link = Link::new(id(key), name.to_owned()).small();
        link.on_click(move |_, window, cx| show(&!open, window, cx))
    }

    fn traits(&self, room: Pixels, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
        let entries = self.entries(4);
        if entries.is_empty() {
            return None;
        }
        // A few traits in a wide pane show the start of their words.
        let summary = room >= READER_MEASURE && entries.len() <= 8;
        let mut column = kit::v_flex().child(title("Traits"));
        let mut links = kit::wrapping_row().gap_x(M);
        let mut texts = Vec::new();
        for (key, entry) in entries {
            let words = entry.body.words();
            let open = self.open(&key);
            let link = self.fold_link(key, &entry.name, cx).hint(words.to_owned());
            if summary {
                let start = Type::ProseCompact;
                let start = kit::text::one_line(start, colors().text, words.to_owned());
                let line = kit::h_flex()
                    .gap(S)
                    .child(link)
                    .child(start.flex_1().min_w_0());
                let text = open.then(|| prose(Some(&entry.meta), words));
                column = column.child(line).children(text);
            } else {
                let label = format!("{} · {}", entry.name, entry.meta);
                links = links.child(link);
                texts.extend(open.then(|| prose(Some(&label), words)));
            }
        }
        Some(column.children((!summary).then_some(links)).children(texts))
    }

    /// The equipped items that are no attack.
    fn equipped(&self, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
        if self.filtered() {
            return None;
        }
        let attacks = self.record.character.attacks.iter();
        let weapons: HashSet<_> = attacks
            .filter_map(|attack| attack["name"].as_str())
            .collect();
        let items = self.record.inventory.iter();
        let items = items.filter(|item| item.equipped && !weapons.contains(item.name.as_str()));
        let mut links = Vec::new();
        let mut texts = Vec::new();
        for item in items {
            let key = self.key(&format!("equipped-{}", item.id));
            if self.open(&key) {
                let printed = item.definition["description"].as_str();
                let printed = printed.or_else(|| item.definition["snippet"].as_str());
                let words = printed.map(splat::character::description_text);
                let words = words.unwrap_or_else(|| "No description supplied.".to_owned());
                texts.push(prose(Some(&item.name), &words));
            }
            let link = self.fold_link(key, &item.name, cx);
            links.push(link.name(format!("Equipped {}", item.name)));
        }
        (!links.is_empty()).then(|| {
            let line = kit::wrapping_row()
                .gap_x(M)
                .child(kit::secondary_text("Equipped"));
            kit::v_flex().child(line.children(links)).children(texts)
        })
    }
}

/// The facts under a spell's name. The reader has the printed labels and the damage.
fn compact_facts(
    entry: &SheetEntry,
    display: &crate::library::reader::SpellDisplay,
    mut matched: Option<String>,
) -> String {
    let shown = [
        "Range",
        "Reach",
        "Casting time",
        "Cast at level",
        "Save DC",
        "Concentration",
    ];
    let preparation = entry.preparation_words();
    let mut facts: Vec<String> = preparation.into_iter().map(str::to_owned).collect();
    for key in shown {
        let Some((_, value)) = display.facts.iter().find(|(label, _)| label == key) else {
            continue;
        };
        let fact = match (key, value.as_str()) {
            ("Concentration", "Yes") => key.to_owned(),
            ("Concentration", _) => continue,
            ("Range" | "Reach", _) => value.replace(" feet", " ft"),
            ("Casting time", "1 action") => "Action".into(),
            ("Casting time", "1 bonus action") => "Bonus action".into(),
            ("Casting time", "1 reaction") => "Reaction".into(),
            ("Casting time", _) => value.replace(" minute", " min").replace(" hour", " hr"),
            _ => format!("{key}: {value}"),
        };
        matched = matched.filter(|m| m != key && !m.starts_with(&format!("{key}: ")));
        facts.push(fact);
    }
    facts.extend(matched);
    facts.join(" · ")
}

fn title(name: &'static str) -> gpui::Div {
    let row = kit::wrapping_row().gap_x(S).min_h(MIN_TARGET);
    row.child(kit::text::stat_heading(name))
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

/// The run's Spells page. The run's own tiles roll the attacks.
pub(super) fn spells(
    root: &SplatRoot,
    record: &EntitySnapshot,
    place: &str,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let sheet = Sheet::new(root, record, place, true);
    let spells = entries(root, record, SPELLS_PAGE);
    let casting = sheet.casting(sheet.groups(&spells).1, cx);
    let none = || kit::secondary_text(crate::design::no_matches("spells"));
    casting.map_or_else(none, |(column, _)| column)
}

/// The page, and the open spell's text for the foot of the pane.
pub(super) fn body(
    root: &SplatRoot,
    record: &EntitySnapshot,
    room: Pixels,
    cx: &Context<SplatRoot>,
) -> (AnyElement, Option<AnyElement>) {
    let place = place("party", record, 0);
    let sheet = Sheet::new(root, record, &place, false);
    let spells = entries(root, record, SPELLS_PAGE);
    let (attacks, levels) = sheet.groups(&spells);
    let rolls = levels.values().flat_map(|level| &level.spells);
    let rolls = rolls.filter(|spell| spell.attack.as_ref().is_some_and(|a| a.chip.can_preview()));
    let actions = sheet.actions(attacks, rolls.count(), cx);
    let (casting, reader) = sheet.casting(levels, cx).unzip();
    let traits = sheet.traits(room, cx);
    let equipped = sheet.equipped(cx);
    let content = kit::v_flex().gap(S);
    let content = if room >= LIST_MEASURE && casting.is_some() && actions.is_some() {
        let left = kit::v_flex().flex_1().min_w_0().gap(S);
        let left = left.children(actions).children(traits).children(equipped);
        let right = div()
            .flex_grow(1.35)
            .flex_basis(px(0.))
            .min_w_0()
            .children(casting);
        let left = kit::target(left, "Actions beside Spellcasting");
        content.child(kit::flex_row().gap(L).child(left).child(right))
    } else if actions.is_none() && casting.is_none() && traits.is_none() {
        let words = crate::design::no_matches("actions, spells or traits");
        content.child(kit::secondary_text(words))
    } else {
        content
            .children(actions)
            .children(casting)
            .children(traits)
            .children(equipped)
    };
    let selection = id(sheet.key("stat-block"));
    let body = kit::v_flex()
        .relative()
        .child(kit::markdown::select::entry(selection, None))
        .child(content)
        .child(kit::markdown::select::end());
    (body.into_any_element(), reader.flatten())
}
