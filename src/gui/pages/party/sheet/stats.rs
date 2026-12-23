//! The checks, saves, skills and field notes that stay beside the sheet's pages.
use super::*;
use crate::gui::theme::{HAIRLINE_WIDTH, LINE_GAP};

const SCORE: Pixels = px(46.);
const CHECK: Pixels = px(48.);
const SAVE: Pixels = px(38.);
const BONUS: Pixels = px(32.);

pub(super) struct Stats<'a> {
    pub record: &'a EntitySnapshot,
    pub host: &'a Host,
    pub roller: Option<usize>,
    pub death_saves: Option<String>,
    pub conditions: Vec<String>,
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
        let skill_width = (self.room - gap) * 0.44;
        let left = kit::v_flex()
            .when(!stacked, |col| col.flex_1())
            .min_w_0()
            .child(self.abilities(pitch, !stacked && self.room < px(410.)))
            .child(self.facts());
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
            .child(kit::markdown::select::end());
        kit::target(columns, format!("{}-stats", self.host.key())).into_any_element()
    }

    fn id(&self, part: impl std::fmt::Display) -> ElementId {
        id(format!("{}-{part}", self.host.key()))
    }

    fn roll(&self, part: String, stat: &str, what: D20, name: &str) -> Option<kit::RollNumber> {
        let bonus = self.record.stat(stat)?;
        let link = RollLink::d20(what, bonus, crate::design::reader::human_label(name));
        let (words, source) = (crate::design::signed(bonus), RollSource::sheet(self.record));
        let number = kit::RollNumber::new(self.id(part), words, Type::Numeral, link, source);
        Some(number.roller(self.roller))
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
        let header = self.found("Ability\nScore\nCheck\nSave", header);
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
            let bonus = |key: String| signed(self.record, &key);
            let words = [
                crate::design::reader::human_label(ability),
                val(self.record, ability),
                bonus(format!("{ability}_modifier")),
                bonus(format!("{ability}_save")),
            ];
            let row = self.found(&words.join("\n"), row);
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
            .child(kit::secondary_text("Proficient"));
        let header = self.found("Skills\nProficient", header);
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
            let mut said = vec![skill.name.clone(), signed(self.record, &skill.stat)];
            said.extend(words.into_iter().chain(short).map(str::to_owned));
            let row = self.found(&said.join("\n"), kit::h_flex().min_h(pitch).child(row));
            kit::target(row, format!("{}-skill-row-{at}", self.host.key()))
        });
        kit::v_flex().child(header).children(rows)
    }

    /// Lets Find mark a row or a line. Each words are once in the panel.
    fn found(&self, words: &str, line: gpui::Div) -> gpui::Div {
        self.host
            .found(self.id(format!("found-{words}")), words, line)
    }

    fn fact(&self, label: &str, value: impl std::fmt::Display) -> gpui::Div {
        let words = kit::fact::words(label, [&value]);
        self.found(&words, kit::fact::fact_line(label, [value]))
    }

    /// What the DM asks for most stands first: who notices, then what is left.
    fn facts(&self) -> gpui::Div {
        let (record, character) = (self.record, &self.record.character);
        let gap = if self.compact { XS } else { M };
        let flow = |facts: Vec<gpui::Div>| {
            let facts = facts.into_iter().map(|fact| fact.max_w_full());
            kit::wrapping_row().gap_x(M).children(facts)
        };
        let group = |title, facts: Vec<gpui::Div>| {
            let heading = kit::text(Type::Group, colors().stat_heading, title);
            let title = self.found(title, heading).mt(gap).pb(XS);
            (!facts.is_empty()).then(|| kit::v_flex().child(title).child(flow(facts)))
        };
        let score = |name, key| format!("{name} {}", val(record, key));
        let passive = [
            score("Perception", "passive_perception"),
            score("Insight", "passive_insight"),
            score("Investigation", "passive_investigation"),
        ];
        let said = format!("Passive:\n{}", passive.join("\n"));
        let passive = self.found(&said, values("Passive", passive.map(kit::body_text)));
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
            Some(self.fact(&mode, feet(stat.value)))
        });
        let inspired = ["No", "Yes"][usize::from(record.initial.inspiration)];
        let mut basics = vec![
            self.fact("Initiative", signed(record, "initiative")),
            self.fact("Speed", speed),
        ];
        basics.extend(speeds);
        basics.extend([
            self.fact("Proficiency", signed(record, "proficiency_bonus")),
            self.fact("Inspiration", inspired),
        ]);
        let saves = self.death_saves.as_ref();
        let saves = saves.map(|saves| self.fact("Death saves", saves));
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
            self.fact(label, names.join(", "))
        });
        let senses = character.senses.iter().map(|sense| {
            let distance = text(&sense["distance"]);
            self.fact(text(&sense["name"]), distance.trim_end_matches('.'))
        });
        let known = character.proficiencies.iter().filter_map(|group| {
            let (group, values) = (text(&group["group"]), text(&group["values"]));
            (!values.is_empty()).then(|| (group != "Languages", self.fact(group, values)))
        });
        let mut known: Vec<_> = known.collect();
        known.sort_by_key(|(after, _)| *after);
        let known = known.into_iter().map(|(_, line)| line).collect();
        kit::v_flex()
            .mt(gap)
            .border_t(HAIRLINE_WIDTH)
            .border_color(colors().rule)
            .pt(XS)
            .child(passive)
            .child(flow(basics))
            .children(saves)
            .children(self.conditions.iter().map(condition))
            .children(group("Resources left", self.resources()))
            .children(group("Defenses & senses", defenses.chain(senses).collect()))
            .children(group("Languages & proficiencies", known))
    }

    fn resources(&self) -> Vec<gpui::Div> {
        let record = self.record;
        let pools = || record.definition.splat_resources.iter();
        let slots = pools().filter(|(_, pool)| stat_block::is_slot(pool));
        let slots: Vec<_> = slots
            .map(|(key, pool)| {
                let level = pool.level.map_or_else(String::new, ordinal);
                stat_block::slots(self.host, self.id(key), record, &level, (key, pool))
            })
            .collect();
        const SLOTS: &str = "Spell slots";
        let slots = match slots.is_empty() {
            true => casts_from_slots(record).then(|| self.fact(SLOTS, "not read from the sheet")),
            false => Some(self.found(&format!("{SLOTS}:"), values(SLOTS, slots))),
        };
        let left = |name: &str, left, max| {
            let said = kit::fact::words(name, [fraction(known(left), max)]);
            let row = self.found(&said, kit::h_flex()).gap(XS).child(label(name));
            row.child(stat_block::left_of(left, max))
        };
        let spent = &record.initial.hit_dice_spent;
        let level = record.character.level;
        let unspent = spent
            .values()
            .fold(level, |left, used| left.saturating_sub(*used));
        let count = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
        let dice = (level > 0 && !spent.is_empty())
            .then(|| left("Hit Dice", Some(count(unspent)), count(level)));
        let pools = pools().filter(|(_, pool)| !stat_block::is_slot(pool));
        let pools = pools.map(|(key, pool)| {
            let now = record.initial.resources.get(key).copied();
            left(&pool.name, now, pool.max)
        });
        slots.into_iter().chain(dice).chain(pools).collect()
    }
}

fn ordinal(n: i64) -> String {
    let end = match n {
        1 => "st",
        2 => "nd",
        3 => "rd",
        _ => "th",
    };
    format!("{n}{end}")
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
