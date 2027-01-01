//! The checks, saves, skills and field notes that stay beside the sheet's pages.
use super::*;
use crate::design::ordinal;
use crate::gui::theme::{HAIRLINE_WIDTH, LINE_GAP, PANEL_MIN_WIDTH};

const SCORE: Pixels = px(46.);
const CHECK: Pixels = px(48.);
const SAVE: Pixels = px(38.);
const BONUS: Pixels = px(32.);

pub(super) struct Stats<'a> {
    pub record: &'a EntitySnapshot,
    pub host: &'a Host,
    pub fight: Option<&'a FightRow>,
    pub roller: Option<usize>,
    pub death_saves: Option<String>,
    pub conditions: Vec<String>,
    /// Why what is left can be older than the HP.
    pub rest_note: Option<String>,
    /// The values that the DM changes here, and the HP where no line above has it.
    pub values: Option<&'a Values<'a>>,
    /// The slots and uses that the import has no pool for.
    pub other_pools: Vec<Step>,
    pub hp: Option<Hp>,
    pub room: Pixels,
    pub compact: bool,
}

fn cell(width: Pixels, contents: impl IntoElement) -> gpui::Div {
    let cell = kit::h_flex().w(width).flex_none().justify_center();
    cell.child(contents)
}

fn label(name: &str) -> gpui::Div {
    kit::text(Type::Body, colors().muted, format!("{name}:"))
}

fn line(label: &str, value: impl std::fmt::Display) -> gpui::Div {
    kit::fact::fact_line(label, [value])
}

/// Values that each stay whole when the line wraps. The first stays beside the label.
fn values(name: &str, values: impl IntoIterator<Item = impl IntoElement>) -> gpui::Div {
    let mut values = values.into_iter();
    let first = kit::h_flex().gap(XS).child(label(name));
    let first = first.children(values.next());
    let line = kit::wrapping_row().w_full().gap_x(M);
    line.child(first).children(values)
}

fn heading(title: &'static str, pitch: Pixels) -> gpui::Div {
    kit::h_flex()
        .min_h(pitch)
        .border_b(HAIRLINE_WIDTH)
        .border_color(colors().rule)
        .child(div().flex_1().child(kit::label(title, 0)))
}

impl Stats<'_> {
    pub(super) fn panel(self) -> AnyElement {
        let stacked = self.room < px(360.);
        let wide = self.room >= px(520.);
        let gap = if wide { L } else { M };
        let pitch = if self.compact {
            MIN_TARGET
        } else {
            Density::Read.row()
        };
        // Keep each roll close to its label. The extra room belongs to the facts.
        let tables = self.room.min(super::super::STATS_MAX);
        let beside = self.room >= tables + gap + PANEL_MIN_WIDTH;
        let skill_width = (tables - gap) * 0.44;
        let abilities = self.abilities(pitch, !stacked && self.room < px(410.));
        let left = if beside {
            abilities.w(tables - gap - skill_width).flex_none()
        } else {
            // The facts can use the whole column. Keep the narrower table
            // against Skills until the facts have a column of their own.
            let abilities = abilities
                .max_w(PANEL_MIN_WIDTH)
                .when(self.room > tables, |table| table.w_full().ml_auto());
            kit::v_flex()
                .when(!stacked, |col| col.flex_1())
                .min_w_0()
                .child(abilities)
                .child(self.facts(false))
        };
        let right = self
            .skills(pitch, stacked || skill_width >= px(190.))
            .when(!stacked, |col| col.w(skill_width).flex_none());
        let selection = self.id(format!("stats-{}", self.record.definition.splat_id));
        let columns = kit::flex_row()
            .relative()
            .when(stacked, |panel| panel.flex_col())
            .gap(gap)
            .child(kit::markdown::select::entry(selection, None))
            .child(left)
            .child(right)
            .children(beside.then(|| self.facts(true).flex_1().min_w_0().max_w(LIST_MEASURE)))
            .child(kit::markdown::select::end());
        kit::target(columns, format!("{}-stats", self.host.key())).into_any_element()
    }

    /// The value, which opens in its place where the DM can change it.
    fn opens(&self, value: SheetValue, name: String, shown: impl IntoElement) -> AnyElement {
        match self.values {
            Some(values) => values.on(value, name, shown),
            None => shown.into_any_element(),
        }
    }

    fn id(&self, part: impl std::fmt::Display) -> ElementId {
        id(format!("{}-{part}", self.host.key()))
    }

    fn roll(&self, part: String, stat: &str, what: D20, name: &str) -> Option<kit::RollNumber> {
        let bonus = self.record.stat(stat)?;
        let link = RollLink::d20(what, bonus, crate::design::reader::human_label(name));
        let (words, source) = (
            crate::design::signed(bonus),
            self.record.definition.splat_name.as_str().into(),
        );
        let id = self.id(format!("{}-{part}", self.record.definition.splat_id));
        let number = kit::RollNumber::new(id, words, Type::Numeral, link, source);
        Some(number.roller(self.roller).in_column())
    }

    fn row(
        roll: Option<kit::RollNumber>,
        label: gpui::Div,
        detail: String,
        column: Pixels,
    ) -> AnyElement {
        match roll {
            Some(roll) => roll.row(label, detail, column).into_any_element(),
            None => kit::h_flex()
                .min_h(MIN_TARGET)
                .child(label.flex_1().min_w_0())
                .child(cell(column, kit::body_text("—")))
                .into_any_element(),
        }
    }

    fn abilities(&self, pitch: Pixels, narrow: bool) -> gpui::Div {
        let header = heading("Ability", pitch)
            .child(cell(SCORE, kit::label("Score", 0)))
            .child(cell(CHECK, kit::label("Check", 0)))
            .child(cell(SAVE, kit::label("Save", 0)));
        let size = if narrow { Type::Small } else { Type::Body };
        let rows = ABILITIES.iter().map(|&ability| {
            let name = crate::design::reader::human_label(ability);
            let score = val(self.record, ability);
            let detail = kit::fact::words(&name, [&score]);
            let score = cell(SCORE, kit::body_text(score));
            let label = kit::h_flex()
                .child(kit::text(size, colors().text, name).flex_1().min_w_0())
                .child(kit::target(
                    score,
                    format!("{}-score-{ability}", self.host.key()),
                ));
            let modifier = format!("{ability}_modifier");
            let check = self.roll(format!("check-{ability}"), &modifier, D20::Check, ability);
            let save = format!("{ability}_save");
            let save = self.roll(format!("save-{ability}"), &save, D20::Save, ability);
            let save = save.map_or_else(
                || kit::body_text("—").into_any_element(),
                IntoElement::into_any_element,
            );
            let check = Self::row(check, label, detail, CHECK);
            let row = kit::h_flex()
                .min_h(pitch)
                .child(div().flex_1().min_w_0().child(check))
                .child(cell(SAVE, save));
            kit::target(row, format!("{}-ability-{ability}", self.host.key()))
        });
        kit::v_flex().child(header).children(rows)
    }

    fn skills(&self, pitch: Pixels, show_ability: bool) -> gpui::Div {
        let dot = || div().size(LINE_GAP).rounded_full();
        let dot = || dot().bg(colors().participant.condition);
        let header = heading("Skills", pitch)
            .gap(XS)
            .child(dot())
            // The scroll bar stands at this edge.
            .child(kit::secondary_text("Proficient").pr(S));
        let rows = skill_order(self.record).into_iter().map(|at| {
            let skill = &self.record.character.skills[at];
            let half = skill.half_proficient && !skill.proficient && !skill.expertise;
            let marks = [
                (skill.expertise, "Expertise", "Exp."),
                (half, "Half proficiency", "Half"),
                (skill.advantage, "Advantage", "Adv."),
                (skill.disadvantage, "Disadvantage", "Dis."),
            ];
            let marks = marks.into_iter().filter(|(on, ..)| *on);
            let proficient = skill.proficient && !skill.expertise;
            let words = proficient.then_some("Proficient").into_iter();
            let words: Vec<_> = words.chain(marks.clone().map(|mark| mark.1)).collect();
            let ability = show_ability.then(|| skill_ability(&skill.name));
            let short: Vec<_> = marks.map(|mark| mark.2).chain(ability).collect();
            let trained = (skill.proficient || skill.expertise).then(dot);
            let label = kit::h_flex()
                .gap(XS)
                .child(cell(S, div().children(trained)))
                .child(kit::body_text(skill.name.clone()).flex_1().min_w_0())
                .children(short.iter().map(|words| kit::secondary_text(*words)));
            let roll = self.roll(format!("skill-{at}"), &skill.stat, D20::Skill, &skill.name);
            let row = Self::row(roll, label, words.join(" · "), BONUS);
            let row = kit::h_flex().min_h(pitch).child(row);
            kit::target(row, format!("{}-skill-row-{at}", self.host.key()))
        });
        kit::v_flex().child(header).children(rows)
    }

    /// What the DM asks for most stands first: who notices, then what is left.
    fn facts(&self, beside: bool) -> gpui::Div {
        let (record, character) = (self.record, &self.record.character);
        let gap = if self.compact { XS } else { M };
        let flow = |facts: Vec<gpui::Div>| {
            let facts = facts.into_iter().map(|fact| fact.max_w_full());
            kit::wrapping_row().gap_x(M).children(facts)
        };
        let group = |title, facts: Vec<gpui::Div>| {
            let heading = kit::text(Type::Group, colors().stat_heading, title);
            let title = heading.mt(gap).pb(XS);
            (!facts.is_empty()).then(|| kit::v_flex().child(title).child(flow(facts)))
        };
        let score = |name, key| format!("{name} {}", val(record, key));
        let passive = [
            score("Perception", "passive_perception"),
            score("Insight", "passive_insight"),
            score("Investigation", "passive_investigation"),
        ];
        let passive = values("Passive", passive.map(kit::body_text));
        let feet = |value| format!("{value} ft");
        let speed = record
            .stat("speed_walking")
            .map_or_else(|| "—".into(), feet);
        let speeds = record.definition.splat_stats.iter();
        let speeds = speeds.filter_map(|(key, stat)| {
            let mode = key
                .strip_prefix("speed_")
                .filter(|mode| *mode != "walking")?;
            let mode = crate::design::reader::human_label(mode);
            Some(line(&mode, feet(stat.value)))
        });
        let inspired = if self.fight.is_some_and(|row| row.spent_inspiration) {
            "Spent in this fight"
        } else if record.initial.inspiration {
            "Yes"
        } else {
            "No"
        };
        let inspired = kit::body_text(inspired);
        let inspired = self.opens(
            SheetValue::Inspiration,
            "Change Inspiration".into(),
            inspired,
        );
        let initiative = self
            .fight
            .map_or_else(|| record.stat("initiative"), |row| row.initiative_bonus);
        let mut basics = vec![
            line(
                "Initiative",
                initiative.map_or_else(|| known(None), crate::design::signed),
            ),
            line("Speed", speed),
        ];
        basics.extend(speeds);
        basics.extend([
            line("Proficiency", signed(record, "proficiency_bonus")),
            kit::wrapping_row()
                .gap_x(XS)
                .child(label("Inspiration"))
                .child(inspired),
        ]);
        let life = self
            .hp
            .map(|hp| values("HP", [super::life(hp, self.values)]));
        let saves = self.death_saves.as_ref();
        let saves = saves.map(|saves| line("Death saves", saves));
        let none = self.values.is_some() && self.conditions.is_empty();
        let condition =
            |line: &String| kit::text(Type::Small, colors().participant.condition, line.clone());
        let defenses = [
            ("Resistance", &character.resistances),
            ("Immunity", &character.immunities),
            ("Vulnerability", &character.vulnerabilities),
        ];
        let defenses = defenses
            .into_iter()
            .filter(|(_, values)| !values.is_empty());
        let defenses = defenses.map(|(label, values)| {
            let names: Vec<_> = values.iter().map(|value| text(&value["name"])).collect();
            line(label, names.join(", "))
        });
        let senses = character.senses.iter().map(|sense| {
            let distance = text(&sense["distance"]);
            line(text(&sense["name"]), distance.trim_end_matches('.'))
        });
        let known = character.proficiencies.iter().filter_map(|group| {
            let (group, values) = (text(&group["group"]), text(&group["values"]));
            (!values.is_empty()).then(|| (group != "Languages", line(group, values)))
        });
        let mut known: Vec<_> = known.collect();
        known.sort_by_key(|(after, _)| *after);
        let known = known.into_iter().map(|(_, line)| line).collect();
        let conditions = self.conditions.iter().map(condition);
        let conditions = conditions.chain(none.then(|| line("Conditions", "None")));
        let conditions: Vec<_> = conditions.collect();
        let conditions = (!conditions.is_empty()).then(|| {
            let lines = kit::v_flex().min_w_0().children(conditions);
            self.opens(SheetValue::Conditions, "Change conditions".into(), lines)
        });
        kit::v_flex()
            .when(!beside, |facts| {
                facts
                    .mt(gap)
                    .border_t(HAIRLINE_WIDTH)
                    .border_color(colors().rule)
            })
            .pt(XS)
            .children(life)
            .children(conditions)
            .children(saves)
            .child(passive)
            .child(flow(basics))
            .children(group("Resources left", self.resources()))
            .children(self.rest_note.clone().map(kit::help))
            .children(group("Defenses & senses", defenses.chain(senses).collect()))
            .children(group("Languages & proficiencies", known))
    }

    fn pool(&self, key: &str, pool: &Pool, shown: impl IntoElement) -> AnyElement {
        let value = SheetValue::Pool(key.to_owned(), pool.name.clone());
        self.opens(value, format!("Change {}", pool.name), shown)
    }

    fn resources(&self) -> Vec<gpui::Div> {
        let record = self.record;
        let pools = || record.definition.splat_resources.iter();
        let slots = pools().filter(|(_, pool)| stat_block::is_slot(pool));
        let slots = slots.map(|(key, pool)| {
            let level = pool.level.map_or_else(String::new, ordinal);
            let slots = stat_block::slots(self.id(key), record, &level, (key, pool));
            self.pool(key, pool, slots)
        });
        let (other_slots, other_uses): (Vec<_>, Vec<_>) = self
            .other_pools
            .iter()
            .partition(|step| step.field != "uses");
        let uses = |step: &Step, shown: gpui::Div| {
            let value = SheetValue::Uses(step.key.clone(), step.field);
            self.opens(value, format!("Change {}", step.name), shown)
        };
        let slots = slots.chain(other_slots.into_iter().map(|step| {
            let level = step.field.trim_start_matches("level").parse();
            let level = level.map_or_else(|_| String::new(), ordinal);
            let level = match step.key.as_str() {
                "pact" => format!("Pact {level}"),
                _ => level,
            };
            let shown = kit::h_flex().gap(XS).child(kit::secondary_text(level));
            uses(step, shown.child(kit::body_text(step.words())))
        }));
        let slots: Vec<_> = slots.collect();
        const SLOTS: &str = "Spell slots";
        let slots = match slots.is_empty() {
            true => casts_from_slots(record).then(|| line(SLOTS, "not read from the sheet")),
            false => Some(values(SLOTS, slots)),
        };
        // A long value goes below its name: the skills stand beside this column.
        let left = |name: &str, left: AnyElement| {
            kit::wrapping_row().gap_x(XS).child(label(name)).child(left)
        };
        let dice = hit_dice(record).map(|(now, level)| {
            left(
                "Hit Dice",
                stat_block::left_of(Some(now), level).into_any_element(),
            )
        });
        let pools = pools().filter(|(_, pool)| !stat_block::is_slot(pool));
        let pools = pools.map(|(key, pool)| {
            let now = record.initial.resources.get(key).copied();
            let now = stat_block::left_of(now, pool.max);
            left(&pool.name, self.pool(key, pool, now))
        });
        let other_uses = other_uses
            .into_iter()
            .map(|step| left(&step.label, uses(step, kit::body_text(step.words()))));
        let companions = array(&record.source.raw["creatures"]).iter();
        let companions = companions.filter(|_| self.values.is_some());
        let companions = companions.filter_map(|companion| {
            let named = [&companion["name"], &companion["definition"]["name"]];
            let name = named.map(text).into_iter().find(|name| !name.is_empty())?;
            let hurt = companion["removedHitPoints"].as_i64().unwrap_or(0);
            let value = SheetValue::Companion(companion["id"].as_u64()?);
            let hurt = kit::body_text(format!("{hurt} damage taken"));
            Some(left(
                name,
                self.opens(value, format!("Change {name}"), hurt),
            ))
        });
        let facts = slots.into_iter().chain(dice).chain(pools).chain(other_uses);
        facts.chain(companions).collect()
    }
}

fn skill_ability(skill: &str) -> &'static str {
    match skill {
        "Athletics" => "Str",
        "Acrobatics" | "Sleight of Hand" | "Stealth" => "Dex",
        "Arcana" | "History" | "Investigation" | "Nature" | "Religion" => "Int",
        "Animal Handling" | "Insight" | "Medicine" | "Perception" | "Survival" => "Wis",
        "Deception" | "Intimidation" | "Performance" | "Persuasion" => "Cha",
        _ => "",
    }
}
