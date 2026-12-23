//! The sheet's attacks, spellbook and traits on one page. Only an attack that the sheet
//! supplies can roll. Printed spell text needs no Lookup entry.
use super::*;
use crate::gui::kit::WithTooltip;
use crate::gui::kit::action_tile;
use crate::gui::theme::FOCUS_WIDTH;
use crate::rolls::{Chip, plain};
use std::collections::{BTreeMap, HashSet};

const SPELL: &str = "spell";

pub(super) fn is_slot(pool: &Pool) -> bool {
    pool.kind.as_deref() == Some("spell_slot")
}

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
    search: String,
    filter: Option<SpellFilter>,
    host: &'a Host,
}

impl<'a> Sheet<'a> {
    fn new(root: &'a SplatRoot, record: &'a EntitySnapshot, host: &'a Host, page: usize) -> Self {
        let place = place(host.key(), record, page);
        let (words, filter) = query(searched(root, &place));
        let search = words.to_lowercase();
        let search = search.replace("unprepared", "not prepared");
        Self {
            root,
            record,
            search,
            filter,
            host,
        }
    }

    /// Party has one spell reader, below the page. Elsewhere each spell opens in place, to
    /// compare them.
    fn one_reader(&self) -> bool {
        matches!(self.host, Host::Party)
    }

    fn key(&self, kind: &str) -> String {
        let id = self.record.definition.splat_id;
        format!("{}-{id}-{kind}", self.host.key())
    }

    fn open(&self, key: &str) -> bool {
        is_open(self.root, key, &self.held(key))
    }

    fn held(&self, key: &str) -> Held {
        self.host.held(&text_id(key))
    }

    fn title(&self, name: &'static str) -> gpui::Div {
        let row = kit::wrapping_row().gap_x(S).min_h(MIN_TARGET);
        row.child(
            self.host
                .words(&self.key("title"), name, kit::text::stat_heading),
        )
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
        let marks = left.filter(|n| (1..=5).contains(&pool.max) && (0..=pool.max).contains(n));
        let marks = marks.map_or_else(
            || kit::secondary_text(fraction(known(left), pool.max)),
            |left| pips(left, pool.max, colors().muted),
        );
        let pact = key
            .starts_with("pact_slots_")
            .then(|| kit::secondary_text("Pact"));
        let row = self
            .host
            .found(id(self.key(key)), &label, kit::h_flex())
            .gap(XS)
            .id(id(self.key(key)))
            .children(pact)
            .child(marks);
        let row = kit::named_target(row, gpui::Role::Label, label.clone());
        row.with_tooltip(label).into_any_element()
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
        let words = format!("{}\n{}\n{facts}", view.name, view.detail);
        let words = self.host.found(id.clone(), &words, kit::v_flex());
        let words = words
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

    fn actions(&self, attacks: Vec<Attack>, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
        let entries = self.entries(1);
        let filtered = self.filtered();
        if filtered && attacks.is_empty() && entries.is_empty() {
            return None;
        }
        let key = self.key("actions");
        let mut keys = entries.iter().map(|(key, _)| key);
        let held = keys.find_map(|key| self.host.held(&line_id(key)).or_else(|| self.held(key)));
        let open = filtered || is_open(self.root, &key, &held);
        let count = kit::text::group_label("Attacks", attacks.len());
        let words = format!("Attacks {}", attacks.len());
        let count = self
            .host
            .found(id(self.key("attacks")), &words, div())
            .child(count);
        let mut header = self.title("Actions").child(count);
        if !filtered && !entries.is_empty() {
            let words = format!("Action descriptions {}", entries.len());
            let link = self.fold_link(key.clone(), &words, held, cx);
            header = header.child(self.name(key, link, &words));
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
        let descriptions = entries.into_iter().flat_map(|(key, entry)| {
            if open {
                vec![entry_row(self.root, self.host, key, &entry, cx)]
            } else {
                folded_row(self.host, &key, &entry).collect()
            }
        });
        let column = kit::v_flex()
            .gap(XS)
            .child(header)
            .children(tiles)
            .children(descriptions)
            .children((!filtered && self.one_reader()).then(|| self.common_actions(cx)));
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
        let numbers = (!self.filtered()).then(|| {
            let facts = casting_facts(self.record);
            let key = self.key("casting");
            let facts = self.host.words(&key, facts, kit::secondary_text);
            facts.id("party-casting-facts").with_tooltip(
                "Spell text shows the printed numbers. Splat does not work out upcasting or this character’s own bonuses.",
            )
        });
        let header = self.title("Spellcasting").children(numbers);
        let mut list = kit::v_flex().gap(L);
        let mut reader = None;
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
            for spell in group.spells {
                let open = self.open(&spell.key);
                let text = open.then(|| self.spell_text(&spell, cx));
                let text = self.host.fold(&spell.key, || spell_words(&spell), text);
                tiles = tiles.child(self.spell_tile(spell, open, cx));
                if self.one_reader() {
                    reader = reader.or(text);
                } else {
                    tiles = tiles.children(text);
                }
            }
            let key = self.key(&format!("none-{level:?}"));
            let empty = || (self.host).words(&key, "No listed spells", kit::secondary_text);
            let tiles = tiles.children(none.then(empty));
            let marker = kit::target(marker, name);
            let group = kit::v_flex().gap(XS).child(marker).child(tiles);
            list = list.child(group);
        }
        let column = kit::v_flex().gap(XS).child(header).child(list);
        Some((kit::target(column, "Party spellcasting"), reader))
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
        let reveal = open && self.one_reader() && self.root.pages.party.reveals(&key);
        let others = self.one_reader().then(|| self.key(SPELL));
        let show = {
            let (key, held) = (key.clone(), self.held(&key));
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
        action_tile::spell(id(key), view, host, kit::clicked(cx, show), roll, |t, _| t)
            .children(reveal.then(|| kit::reveal::reveal(kit::reveal::Align::Least)))
    }

    fn spell_text(&self, spell: &Spell, cx: &Context<SplatRoot>) -> gpui::Div {
        let name = &spell.entry.name;
        let (key, held) = (spell.key.clone(), self.held(&spell.key));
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
        let close = Link::new(part("close"), "Close")
            .name(format!("Close {name}"))
            .small()
            .on_click(kit::clicked(cx, move |root| {
                close(root, &key, &held);
            }));
        let text = kit::spell::compact(part("description"), &spell.display, None, false);
        let words = kit::v_flex()
            .gap(XS)
            .child(kit::markdown::select::entry(part("text"), None))
            .child(text.max_w(READER_MEASURE))
            .child(kit::markdown::select::end());
        let reveal = !self.one_reader() && self.root.pages.party.reveals(&spell.key);
        let title = action_tile::spell_heading(name.clone(), level_name(spell.entry.level))
            .relative()
            .children(reveal.then(|| kit::reveal::reveal(kit::reveal::Align::Least)))
            .children(lookup)
            .child(close);
        let reader = action_tile::spell_reader(part("reader"), title, words);
        let reader = match self.one_reader() {
            true => reader.max_h(gpui::relative(0.4)),
            false => reader.w_full(),
        };
        kit::target(reader, "Spell reader")
    }

    /// The whole text of a trait or an item.
    fn text(&self, key: &str, label: &str, words: &str) -> Option<AnyElement> {
        let text = self.open(key).then(|| prose(Some(label), words));
        self.host.fold(key, || format!("{label}\n{words}"), text)
    }

    /// The link of a fold with the name of a trait or an item, which Find can mark.
    fn name(&self, key: String, link: Link, words: &str) -> gpui::Div {
        self.host.found(id(key), words, div()).child(link)
    }

    fn fold_link(&self, key: String, name: &str, held: Held, cx: &Context<SplatRoot>) -> Link {
        let open = is_open(self.root, &key, &held);
        let show = toggle(key.clone(), held, cx);
        let link = Link::new(id(key), name.to_owned()).small();
        link.on_click(move |_, window, cx| show(&!open, window, cx))
    }

    /// A few traits in a wide sheet have the start of their text beside the name.
    fn traits(&self, room: Pixels, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
        let entries = self.entries(4);
        if entries.is_empty() {
            return None;
        }
        let starts = room >= READER_MEASURE && entries.len() <= 8;
        let mut column = kit::v_flex().child(self.title("Traits"));
        let mut links = kit::wrapping_row().gap_x(M);
        let mut texts = Vec::new();
        for (key, entry) in entries {
            let words = entry.body.words();
            let label = format!("{} · {}", entry.name, entry.meta);
            let text = self.text(&key, &label, words);
            let link = self.fold_link(key.clone(), &entry.name, self.held(&key), cx);
            let link = self.name(key, link.hint(words.to_owned()), &entry.name);
            if starts {
                let start =
                    kit::text::one_line(Type::ProseCompact, colors().text, words.to_owned());
                let line = kit::h_flex().gap(S).child(link);
                column = column
                    .child(line.child(start.flex_1().min_w_0()))
                    .children(text);
            } else {
                links = links.child(link);
                texts.extend(text);
            }
        }
        Some(column.child(links).children(texts))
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
            texts.extend(self.text(&key, &item.name, &definition_words(&item.definition)));
            let link = self.fold_link(key.clone(), &item.name, self.held(&key), cx);
            let link = link.name(format!("Equipped {}", item.name));
            row = row.child(self.name(key, link, &item.name));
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
    let sheet = Sheet::new(root, record, host, SPELLS_PAGE);
    let spells = entries(root, record, SPELLS_PAGE);
    let casting = sheet.casting(sheet.groups(&spells).1, cx);
    let none = || kit::secondary_text(crate::design::no_matches("spells"));
    casting.map_or_else(none, |(column, _)| column)
}

pub(super) fn body(
    root: &SplatRoot,
    record: &EntitySnapshot,
    host: &Host,
    room: Pixels,
    cx: &Context<SplatRoot>,
) -> (AnyElement, Option<AnyElement>) {
    let sheet = Sheet::new(root, record, host, 0);
    let spells = entries(root, record, SPELLS_PAGE);
    let (attacks, levels) = sheet.groups(&spells);
    let actions = sheet.actions(attacks, cx);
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
