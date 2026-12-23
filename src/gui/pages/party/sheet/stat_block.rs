//! The sheet's attacks, spellbook and traits on one page, with the equipment and the background
//! beside them in a larger window. Only an attack that the sheet supplies can roll. Printed spell
//! text needs no Lookup entry.
use super::*;
use crate::gui::kit::WithTooltip;
use crate::gui::kit::action_tile;
use crate::gui::theme::FOCUS_WIDTH;
use crate::rolls::{Chip, plain};
use std::collections::{BTreeMap, HashSet};

const SPELL: &str = "spell";
/// Two attack tiles or two spell tiles fit in the narrowest column.
const COLUMN: Pixels = px(360.);

/// How many columns the stat block fills in this room.
pub(super) fn columns(room: Pixels) -> usize {
    (((room + L) / (COLUMN + L)).floor() as usize).clamp(1, 4)
}

/// The pages that stand beside the actions and the spells, so they need no tab.
pub(super) fn beside(page: usize, columns: usize) -> bool {
    match page {
        EQUIPMENT_PAGE => columns > 1,
        BACKGROUND_PAGE => columns > 3,
        _ => false,
    }
}

pub(super) fn is_slot(pool: &Pool) -> bool {
    pool.kind.as_deref() == Some("spell_slot")
}

/// What is left of a pool: a mark for each use while the marks can be counted at a glance, then
/// the number.
pub(super) fn left_of(left: Option<i64>, max: i64) -> gpui::Div {
    let marks = left.filter(|n| (1..=6).contains(&max) && (0..=max).contains(n));
    let marks = marks.map(|left| {
        let (full, empty) = (colors().muted, colors().field_border);
        kit::h_flex().gap(FOCUS_WIDTH).children((0..max).map(|i| {
            div()
                .size(S)
                .rounded(HAIRLINE_WIDTH)
                .border(HAIRLINE_WIDTH)
                .border_color(if i < left { full } else { empty })
                .when(i < left, |pip| pip.bg(full))
        }))
    });
    let number = kit::body_text(fraction(known(left), max));
    kit::h_flex()
        .flex_none()
        .gap(XS)
        .children(marks)
        .child(number)
}

/// The spell slots of one level, named by the sheet's own words.
pub(super) fn slots(
    host: &Host,
    id: ElementId,
    record: &EntitySnapshot,
    label: &str,
    (key, pool): (&String, &Pool),
) -> AnyElement {
    let left = record.initial.resources.get(key).copied();
    let words = format!("{} · {}", pool.name, uses_left(record, key, pool));
    let label = match key.starts_with("pact_slots_") {
        true => format!("Pact {label}").trim().to_owned(),
        false => label.to_owned(),
    };
    let said = format!("{label}\n{words}");
    let row = host
        .found(id.clone(), &said, kit::h_flex())
        .gap(XS)
        .id(id)
        .children((!label.is_empty()).then(|| kit::secondary_text(label)))
        .child(left_of(left, pool.max));
    let row = kit::named_target(row, gpui::Role::Label, words.clone());
    row.with_tooltip(words).into_any_element()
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
    search: String,
    filter: Option<SpellFilter>,
    host: &'a Host,
}

impl<'a> Sheet<'a> {
    fn new(root: &'a SplatRoot, record: &'a EntitySnapshot, host: &'a Host) -> Self {
        let (words, filter) = asked(root, record, place(host.key(), record));
        let search = plain_words(words).replace("unprepared", "not prepared");
        Self {
            root,
            record,
            search,
            filter,
            host,
        }
    }

    /// Party reads one spell at a time. Elsewhere the DM compares spells.
    fn party(&self) -> bool {
        matches!(self.host, Host::Party)
    }

    fn key(&self, kind: &str) -> String {
        let id = self.record.definition.splat_id;
        format!("{}-{id}-{kind}", self.host.key())
    }

    fn open(&self, key: &str) -> bool {
        self.root.pages.party.open.contains(key) || self.host.held(key).is_some()
    }

    fn title(&self, name: &'static str) -> gpui::Div {
        let row = kit::wrapping_row().gap_x(S).min_h(MIN_TARGET);
        let key = self.key("title");
        row.child(self.host.words(&key, name, kit::text::stat_heading))
    }

    fn casts(&self) -> bool {
        let casting = &self.record.character.casting;
        let facts = ["spellAttacks", "saveDcs", "modifiers"];
        has_spells(self.record) || facts.iter().any(|key| !array(&casting[*key]).is_empty())
    }

    fn filtered(&self) -> bool {
        !self.search.is_empty() || self.filter.is_some()
    }

    fn matches(&self, words: &str) -> bool {
        self.search.is_empty() || plain_words(words).contains(&self.search)
    }

    fn entry_matches(&self, entry: &SheetEntry) -> bool {
        holds(entry, &self.search)
    }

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
                    key: self.key(&format!("{SPELL}-{at}-{:?}-{:?}", entry.name, entry.level)),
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
                let slot = id(self.key(key));
                let slots = slots(self.host, slot, self.record, "", (key, pool));
                levels.entry(level).or_default().slots.push(slots);
            }
        }
        let attacks = attacks.into_iter().flatten();
        let attacks = attacks.filter(|a| self.filter.is_none() && self.matches(&a.view.label));
        (attacks.collect(), levels)
    }

    fn attack(&self, attack: Attack) -> AnyElement {
        let id = id(self.key(&format!("attack-{}", attack.place)));
        let (chip, view) = (attack.chip, attack.view);
        if chip.can_preview() {
            let roll = action_tile::Roll {
                view,
                link: chip.link,
                occurrence: chip.spell_occurrence,
                ctx: Some(&self.root.ctx),
                source: &RollSource::sheet(self.record),
            };
            return action_tile::tile(id, roll, self.host.find()).into_any_element();
        }
        let facts = view.facts.as_deref().unwrap_or_default();
        let said = format!("{}\n{}\n{facts}", view.name, view.detail);
        let words = self.host.found(id.clone(), &said, kit::v_flex());
        let words = words
            .id(id)
            .child(kit::body_text(view.name))
            .child(kit::secondary_text(view.detail))
            .children(view.facts.map(kit::secondary_text));
        kit::named_target(words, gpui::Role::Label, view.label).into_any_element()
    }

    fn entries(&self, page: usize) -> Vec<(String, SheetEntry)> {
        let entries = entries(self.root, self.record, page);
        let entries = entries.iter().enumerate();
        let entries =
            entries.filter(|(_, entry)| self.filter.is_none() && self.entry_matches(entry));
        let key = |at, name| self.key(&format!("entry-{page}-{at}-{name:?}"));
        let entries = entries.map(|(at, entry)| (key(at, &entry.name), entry.clone()));
        entries.collect()
    }

    fn actions(&self, attacks: Vec<Attack>, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
        // The actions that no trait on this page says.
        let entries = self.entries(0);
        let filtered = self.filtered();
        if filtered && attacks.is_empty() && entries.is_empty() {
            return None;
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
        let column = kit::v_flex()
            .gap(XS)
            .child(self.title("Actions"))
            .children(tiles)
            .children(self.words(entries, cx))
            .children((!filtered && self.party()).then(|| self.common_actions(cx)));
        Some(kit::target(column, "Party actions"))
    }

    fn words(
        &self,
        entries: Vec<(String, SheetEntry)>,
        cx: &Context<SplatRoot>,
    ) -> impl Iterator<Item = gpui::Div> {
        let whole = !self.search.is_empty();
        let entries = entries.into_iter();
        entries.map(move |(key, entry)| entry_words(self.root, self.host, key, &entry, whole, cx))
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

    fn casting(&self, mut levels: Levels, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
        if levels.is_empty() && (self.filtered() || !self.casts()) {
            return None;
        }
        let numbers = (!self.filtered()).then(|| {
            let (key, facts) = (self.key("casting"), casting_facts(self.record));
            let facts = self.host.words(&key, facts, kit::secondary_text);
            facts.id("party-casting-facts").with_tooltip(
                "Spell text shows the printed numbers. Splat does not work out upcasting or this character’s own bonuses.",
            )
        });
        let header = self.title("Spellcasting").children(numbers);
        let mut list = kit::v_flex().gap(L);
        let other = levels.remove(&None);
        for (level, group) in levels.into_iter().chain(other.map(|other| (None, other))) {
            let label = level_name(level);
            let spells = if level == Some(0) { "" } else { " spells" };
            let name = format!("{label}{spells} {}", group.spells.len());
            let heading = |label| kit::text(Type::Heading, colors().text, label);
            let marker = kit::wrapping_row()
                .gap_x(S)
                .child(self.host.words(&self.key("level"), label, heading))
                .children(group.slots);
            let none = group.spells.is_empty();
            let mut tiles = kit::flex_row().flex_wrap().gap(XS);
            let mut open = Vec::new();
            for spell in group.spells {
                let reads = self.open(&spell.key);
                let text = reads.then(|| self.spell_text(&spell, cx));
                open.extend(self.host.fold(&spell.key, || spell_words(&spell), text));
                tiles = tiles.child(self.spell_tile(spell, reads, cx));
            }
            let key = self.key(&format!("none-{level:?}"));
            let empty = || (self.host).words(&key, "No listed spells", kit::secondary_text);
            let tiles = tiles.children(none.then(empty));
            let marker = kit::target(marker, name);
            let group = kit::v_flex().gap(XS).child(marker).child(tiles);
            list = list.child(group.children(open));
        }
        let column = kit::v_flex().gap(XS).child(header).child(list);
        Some(kit::target(column, "Party spellcasting"))
    }

    fn spell_tile(&self, spell: Spell, open: bool, cx: &Context<SplatRoot>) -> gpui::Div {
        let Spell { key, facts, .. } = spell;
        let name = &spell.entry.name;
        let mut view = plain::spell_tile(name, &facts, spell.display);
        let source = RollSource::sheet(self.record);
        let roll = spell.attack.and_then(|attack| {
            let (chip, tile) = (attack.chip, attack.view);
            if chip.can_preview() && !matches!(self.host, Host::Run) {
                return Some(action_tile::Roll {
                    view: tile,
                    link: chip.link,
                    occurrence: chip.spell_occurrence,
                    ctx: Some(&self.root.ctx),
                    source: &source,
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
        let closed = !open && self.root.pages.party.reveals(&key);
        let others = self.party().then(|| self.key(SPELL));
        let show = {
            let (key, held) = (key.clone(), self.host.held(&key));
            move |root: &mut SplatRoot| {
                let state = &mut root.pages.party;
                if let Some(spells) = &others {
                    state.open.retain(|at| !at.starts_with(spells));
                }
                if open {
                    return close(root, &key, &held);
                }
                state.open.insert(key.clone());
                state.reveal.set(Some(key.clone()));
            }
        };
        let host = action_tile::SpellHost::Sheet(open, self.host.find());
        let show = kit::clicked(cx, show);
        action_tile::spell(id(key), view, host, show, roll, |tile, part| {
            tile.take_keyboard(closed && part == name)
        })
    }

    fn spell_text(&self, spell: &Spell, cx: &Context<SplatRoot>) -> gpui::Div {
        let name = &spell.entry.name;
        let (key, held) = (spell.key.clone(), self.host.held(&spell.key));
        let part = |part: &str| id(format!("{}-{part}", spell.key));
        let lookup = self.root.app.lookup.index().and_then(|index| {
            let to = index.bold_name(name);
            let at = to.object().and_then(|id| index.position(id))?;
            (index.items[at].entry.kind == "spell").then(|| to.clone())
        });
        let lookup = lookup.map(|to| {
            let link = Link::object(part("lookup"), "Read in Lookup", Some(to.clone())).small();
            if let Host::Reader { open, .. } = self.host {
                let open = open.clone();
                return link.on_click(move |_, window, cx| open(&to, window, cx));
            }
            link.on_click(kit::clicked(cx, move |root| {
                root.app.notes_give_way();
                root.app.lookup.open_destination(&to);
            }))
        });
        let reveal = self.root.pages.party.reveals(&key);
        if self.party() {
            *self.root.pages.party.reading.borrow_mut() = Some(key.clone());
        }
        let close = Link::new(part("close"), "Close")
            .name(format!("Close {name}"))
            .small()
            .on_click(kit::clicked(cx, move |root| {
                close(root, &key, &held);
                root.pages.party.close_spell(key.clone())
            }));
        let text = kit::spell::compact(part("description"), &spell.display, None, false);
        let words = kit::v_flex()
            .gap(XS)
            .child(kit::markdown::select::entry(part("text"), None))
            .child(text.max_w(READER_MEASURE))
            .child(kit::markdown::select::end());
        let title = action_tile::spell_heading(name.clone(), level_name(spell.entry.level))
            .children(lookup)
            .child(close);
        let reader = action_tile::spell_reader(title, words)
            .relative()
            .children(reveal.then(|| kit::reveal::reveal(kit::reveal::Align::Least)));
        kit::target(reader, "Spell reader")
    }

    fn fold_link(&self, key: String, name: &str, cx: &Context<SplatRoot>) -> Link {
        let open = self.open(&key);
        let show = toggle(key.clone(), self.host.held(&key), cx);
        let link = Link::new(id(key), name.to_owned()).small();
        link.on_click(move |_, window, cx| show(&!open, window, cx))
    }

    fn traits(&self, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
        let entries = self.entries(TRAITS_PAGE);
        let column = kit::v_flex().gap(XS).child(self.title("Traits"));
        let column = kit::target(column, "Party traits");
        (!entries.is_empty()).then(|| column.children(self.words(entries, cx)))
    }

    fn equipment(&self, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
        let entries = entries(self.root, self.record, EQUIPMENT_PAGE);
        let found = self.search.is_empty() || entries.iter().any(|e| self.entry_matches(e));
        let shows = self.filter.is_none() && found;
        let items = || equipment(self.root, self.record, self.host.key(), &self.search, cx);
        let column = kit::v_flex().child(self.title("Equipment"));
        shows.then(|| kit::target(column.child(items()), "Party equipment"))
    }

    fn equipped(&self, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
        let attacks = self.record.character.attacks.iter();
        let weapons: HashSet<_> = attacks
            .filter_map(|attack| attack["name"].as_str())
            .collect();
        let mut row = kit::wrapping_row().gap_x(M);
        let label = self.key("equipped");
        row = row.child(self.host.words(&label, "Equipped", kit::secondary_text));
        let mut texts = Vec::new();
        let items = self.record.inventory.iter().filter(|item| item.equipped);
        let mut items = items
            .filter(|item| !self.filtered() && !weapons.contains(item.name.as_str()))
            .peekable();
        items.peek()?;
        for item in items {
            let key = self.key(&format!("equipped-{}", item.id));
            let words = definition_words(&item.definition);
            let text = self.open(&key).then(|| prose(Some(&item.name), &words));
            let said = || format!("{}\n{words}", item.name);
            texts.extend(self.host.fold(&key, said, text));
            let link = self.fold_link(key.clone(), &item.name, cx);
            let link = link.name(format!("Equipped {}", item.name));
            row = row.child(self.host.found(id(key), &item.name, div()).child(link));
        }
        Some(kit::v_flex().child(row).children(texts))
    }
}

/// The words of a spell's reader.
fn spell_words(spell: &Spell) -> String {
    let display = &spell.display;
    let mut words = vec![spell.entry.name.clone(), level_name(spell.entry.level)];
    let facts = display.facts.iter();
    words.extend(facts.map(|(label, value)| kit::fact::words(label, [value])));
    words.push(display.description.replace(['*', '_'], ""));
    words.join("\n")
}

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
    let mut facts = vec![entry.meta.clone()];
    facts.retain(|words| !words.is_empty());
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

fn level_name(level: Option<u64>) -> String {
    match level {
        Some(0) => "Cantrips".to_owned(),
        Some(n) => format!("Level {n}"),
        None => "Other".to_owned(),
    }
}

pub(super) fn spells(
    root: &SplatRoot,
    record: &EntitySnapshot,
    host: &Host,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let sheet = Sheet::new(root, record, host);
    let spells = entries(root, record, SPELLS_PAGE);
    let none = || kit::secondary_text(crate::design::no_matches("spells"));
    let casting = sheet.casting(sheet.groups(&spells).1, cx);
    casting.unwrap_or_else(none)
}

/// What the search looks in.
pub(super) fn searches(columns: usize) -> &'static str {
    match columns {
        1 => "actions, spells or traits",
        _ => "actions, spells, traits or items",
    }
}

/// The groups fill the columns from the left: what the character does, then what they own and who
/// they are. A filter empties a column and moves none.
pub(super) fn body(
    root: &SplatRoot,
    record: &EntitySnapshot,
    host: &Host,
    columns: usize,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let sheet = Sheet::new(root, record, host);
    let spells = entries(root, record, SPELLS_PAGE);
    let (attacks, levels) = sheet.groups(&spells);
    let (actions, traits) = (sheet.actions(attacks, cx), sheet.traits(cx));
    let casting = sheet.casting(levels, cx);
    let items = match columns {
        1 => sheet.equipped(cx),
        _ => sheet.equipment(cx),
    };
    let groups = [&actions, &casting, &traits, &items];
    let none = groups.iter().all(|group| group.is_none());
    let wide = columns > 3;
    let casts = sheet.casts();
    let searches = searches(columns);
    let columns = match columns {
        1 => vec![vec![actions, casting, traits, items]],
        2 if casts => vec![vec![actions, traits], vec![casting, items]],
        2 => vec![vec![actions, traits], vec![items]],
        _ if casts => vec![vec![actions, traits], vec![casting], vec![items]],
        _ => vec![vec![actions], vec![traits], vec![items]],
    };
    let column = || kit::v_flex().flex_1().min_w_0().gap(M);
    let mut content = kit::flex_row().gap(L);
    if none {
        let words = crate::design::no_matches(searches);
        content = content.child(kit::secondary_text(words));
    } else {
        let columns = columns.into_iter();
        content =
            content.children(columns.map(|groups| column().children(groups.into_iter().flatten())));
    }
    let content = content.children(wide.then(|| {
        let life = || kit::target(div().child(background(record)), "Party background");
        column().children((!sheet.filtered()).then(life))
    }));
    let selection = id(sheet.key("stat-block"));
    kit::v_flex()
        .relative()
        .child(kit::markdown::select::entry(selection, None))
        .child(content)
        .child(kit::markdown::select::end())
        .into_any_element()
}
