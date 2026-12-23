//! The checks, saves, skills and field notes that stay beside the sheet's pages. The Stat block
//! owns spell slots.
use super::*;
use crate::gui::theme::{HAIRLINE_WIDTH, LINE_GAP};

const SCORE: Pixels = px(42.);
const CHECK: Pixels = px(44.);
const SAVE: Pixels = px(36.);
const BONUS: Pixels = px(32.);

pub(super) struct Stats<'a> {
    pub record: &'a EntitySnapshot,
    pub host: &'a Host,
    pub roller: Option<usize>,
    pub live: Option<&'a LiveValues>,
    pub conditions: Vec<String>,
    pub note: Option<String>,
    pub room: Pixels,
    pub compact: bool,
}

fn cell(width: Pixels, contents: impl IntoElement) -> gpui::Div {
    let cell = kit::h_flex().w(width).flex_none().justify_center();
    cell.child(contents)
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
            let short: Vec<_> = marks.clone().map(|mark| mark.2).chain(ability).collect();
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

    fn line(&self, words: impl Into<String>, draw: fn(String) -> gpui::Div) -> gpui::Div {
        self.host.words(&self.host.key().to_owned(), words, draw)
    }

    fn metric(&self, label: &str, value: impl Into<String>) -> gpui::Div {
        let value = value.into();
        let words = format!("{label}: {value}");
        let value = kit::text(Type::Strong, colors().text, value).flex_none();
        let line = kit::fact::score_line(&format!("{label}:"), value, px(320.));
        self.found(&words, line)
    }

    fn fact(&self, label: &str, value: &str) -> gpui::Div {
        let line = kit::fact::fact_line(label, [value]);
        self.found(&kit::fact::words(label, [value]), line)
    }

    fn resource(&self, name: &str, left: Option<i64>, max: i64) -> gpui::Div {
        let marks = left.filter(|n| (1..=6).contains(&max) && (0..=max).contains(n));
        let marks = marks.map(|n| stat_block::pips(n, max, colors().accent));
        let words = crate::design::fraction(splat_party::party_bar::known(left), max);
        let said = format!("{name}: {words}");
        let words = kit::text(Type::Strong, colors().text, words);
        let left = kit::h_flex()
            .flex_none()
            .gap(XS)
            .children(marks)
            .child(words);
        let line = kit::fact::score_line(&format!("{name}:"), left, px(320.));
        self.found(&said, line)
    }

    fn facts(&self) -> gpui::Div {
        let (record, character) = (self.record, &self.record.character);
        let gap = if self.compact { XS } else { M };
        let two = |a: gpui::Div, b: gpui::Div| {
            let row = kit::h_flex().gap(S);
            row.child(a.flex_1().min_w_0()).child(b.flex_1().min_w_0())
        };
        let feet = |value: &dyn std::fmt::Display| format!("{value} ft");
        let speed = record
            .stat("speed_walking")
            .map_or_else(|| "—".into(), |v| feet(&v));
        let inspired = if record.initial.inspiration {
            "Yes"
        } else {
            "No"
        };
        let group = |title| {
            let title = self.line(title, |title| {
                kit::text(Type::Group, colors().stat_heading, title)
            });
            title.mt(gap).pb(XS)
        };
        let initiative = self.metric("Initiative", signed(record, "initiative"));
        let proficiency = self.metric("Proficiency", signed(record, "proficiency_bonus"));
        let saves = overview_death_saves(record, self.live);
        let saves = saves.map(|saves| kit::fact::words("Death saves", [saves]));
        let condition = |line| kit::text(Type::Small, colors().participant.condition, line);
        let investigation = val(record, "passive_investigation");
        let speeds = record
            .definition
            .splat_stats
            .iter()
            .filter_map(|(key, stat)| {
                let mode = key
                    .strip_prefix("speed_")
                    .filter(|mode| *mode != "walking")?;
                Some(self.metric(&crate::design::reader::human_label(mode), feet(&stat.value)))
            });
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
            self.fact(label, &names.join(", "))
        });
        let senses = character.senses.iter().map(|sense| {
            let distance = text(&sense["distance"]);
            let feet = distance
                .strip_suffix(" ft.")
                .map(|feet| format!("{feet} ft"));
            self.metric(
                text(&sense["name"]),
                feet.unwrap_or_else(|| distance.to_owned()),
            )
        });
        let spent = &record.initial.hit_dice_spent;
        let level = character.level;
        let left = spent
            .values()
            .fold(level, |left, used| left.saturating_sub(*used));
        let count = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
        let dice = (level > 0 && !spent.is_empty())
            .then(|| self.resource("Hit Dice", Some(count(left)), count(level)));
        let pools = record.definition.splat_resources.iter();
        let pools = pools
            .filter(|(_, pool)| !stat_block::is_slot(pool))
            .map(|(key, pool)| {
                self.resource(
                    &pool.name,
                    record.initial.resources.get(key).copied(),
                    pool.max,
                )
            });
        let resources: Vec<_> = dice.into_iter().chain(pools).collect();
        let proficiencies = character.proficiencies.iter().filter_map(|group| {
            let values = text(&group["values"]);
            (!values.is_empty()).then(|| self.fact(text(&group["group"]), values))
        });
        let proficiencies: Vec<_> = proficiencies.collect();
        kit::v_flex()
            .mt(gap)
            .border_t(HAIRLINE_WIDTH)
            .border_color(colors().rule)
            .pt(XS)
            .child(two(initiative, self.metric("Speed", speed)))
            .child(two(proficiency, self.metric("Inspiration", inspired)))
            .children(saves.map(|saves| self.line(saves, kit::secondary_text)))
            .children(self.note.clone().map(kit::secondary_text))
            .children(self.conditions.iter().cloned().map(condition))
            .child(group("Defenses & senses"))
            .child(self.metric("Passive Investigation", investigation))
            .children(speeds)
            .children(defenses)
            .children(senses)
            .children((!resources.is_empty()).then(|| group("Resources left")))
            .children(resources)
            .children((!proficiencies.is_empty()).then(|| group("Proficiencies & languages")))
            .children(proficiencies)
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
