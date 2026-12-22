//! The checks, saves, skills and field notes that stay beside the sheet's pages. The Stat block
//! owns spell slots.
use super::*;
use crate::gui::theme::{HAIRLINE_WIDTH, LINE_GAP};
use splat_character::character::Check;

const SCORE: Pixels = px(42.);
const CHECK: Pixels = px(44.);
const SAVE: Pixels = px(36.);
const BONUS: Pixels = px(32.);

/// Who shows the panel, and what the fight says beside the sheet.
pub(super) struct Stats<'a> {
    pub record: &'a EntitySnapshot,
    /// Before each element's id.
    pub key: &'static str,
    /// The run's row whose numbers roll.
    pub roller: Option<usize>,
    pub live: Option<&'a LiveValues>,
    pub conditions: Vec<String>,
    pub note: Option<String>,
    pub room: Pixels,
    /// A low window: close lines.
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
    pub(super) fn panel(self, root: &SplatRoot, cx: &Context<SplatRoot>) -> AnyElement {
        let stacked = self.room < px(360.);
        let wide = self.room >= px(520.);
        let gap = if wide { L } else { M };
        let pitch = match (self.compact, wide) {
            (true, _) => MIN_TARGET,
            (_, true) => Density::Scan.row(),
            _ => Density::Read.row(),
        };
        let skill_width = (self.room - gap) * 0.44;
        let left = kit::v_flex()
            .when(!stacked, |col| col.flex_1())
            .min_w_0()
            .child(self.abilities(pitch, !stacked && self.room < px(410.)))
            .child(self.facts());
        let right = self
            .skills(root, pitch, stacked || skill_width >= px(190.), cx)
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
        kit::target(columns, format!("{}-stats", self.key)).into_any_element()
    }

    fn id(&self, part: impl std::fmt::Display) -> ElementId {
        id(format!("{}-{part}", self.key))
    }

    /// A d20 roll for an ability, a save or a skill, named in book case.
    fn roll(&self, part: String, stat: &str, what: D20, name: &str) -> Option<kit::RollNumber> {
        let bonus = self.record.stat(stat)?;
        let link = RollLink::d20(what, bonus, crate::design::reader::human_label(name));
        let (words, source) = (crate::design::signed(bonus), RollSource::sheet(self.record));
        let number = kit::RollNumber::new(self.id(part), words, Type::Numeral, link, source);
        Some(number.roller(self.roller))
    }

    /// The whole row rolls. A missing bonus keeps the other fields on the same grid.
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
            let detail = kit::fact::tile_label(&name, &score);
            let score = cell(SCORE, kit::body_text(score));
            let label = kit::h_flex()
                .child(kit::text(size, colors().text, name).flex_1().min_w_0())
                .child(kit::target(score, format!("{}-score-{ability}", self.key)));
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
            kit::target(row, format!("{}-ability-{ability}", self.key))
        });
        kit::v_flex().child(header).children(rows)
    }

    fn skills(
        &self,
        root: &SplatRoot,
        pitch: Pixels,
        show_ability: bool,
        cx: &Context<SplatRoot>,
    ) -> gpui::Div {
        const KEY: &str = "party-skill-key";
        let open = root.pages.party.open.contains(KEY);
        let show = toggle(KEY.to_owned(), cx);
        let key = Link::new(KEY, if open { "Hide key" } else { "Proficient" })
            .small()
            .name("Skill marks")
            .hint("Show or hide the skill key")
            .on_click(move |_, window, cx| show(&!open, window, cx));
        let header = heading("Skills", pitch)
            .gap(XS)
            .child(Mark::Proficient.symbol())
            .child(key);
        let rows = skill_order(self.record).into_iter().map(|at| {
            let skill = &self.record.character.skills[at];
            let marks = marks(skill);
            let words: Vec<_> = marks.iter().flatten().map(|mark| mark.label()).collect();
            let trained = div().children(marks[0].map(Mark::symbol));
            let label = kit::h_flex()
                .child(cell(M, trained))
                .child(kit::body_text(skill.name.clone()).flex_1().min_w_0())
                .children(marks.into_iter().skip(1).flatten().map(Mark::symbol))
                .children(show_ability.then(|| kit::secondary_text(skill_ability(&skill.name))));
            let roll = self.roll(format!("skill-{at}"), &skill.stat, D20::Skill, &skill.name);
            let row = Self::row(roll, label, words.join(" · "), BONUS);
            let row = kit::h_flex().min_h(pitch).child(row);
            kit::target(row, format!("{}-skill-row-{at}", self.key))
        });
        let legend = open.then(|| {
            let marks = Mark::ALL.map(|mark| {
                let mark_cell = cell(M, mark.symbol());
                let words = kit::secondary_text(mark.label());
                kit::h_flex().gap(XS).child(mark_cell).child(words)
            });
            let keys = "Hold Shift for advantage or Ctrl for disadvantage.";
            kit::v_flex()
                .py(XS)
                .children(marks)
                .child(kit::secondary_text(keys))
        });
        kit::v_flex().child(header).children(legend).children(rows)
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
            let title = kit::text(Type::Group, colors().stat_heading, title);
            title.mt(gap).pb(XS)
        };
        let description = |name: &str, value: &str| {
            if self.compact {
                kit::text(Type::Small, colors().text, kit::fact::words(name, [value]))
            } else {
                kit::fact::fact_line(name, [value])
            }
        };
        let initiative = metric("Initiative", signed(record, "initiative"));
        let proficiency = metric("Proficiency", signed(record, "proficiency_bonus"));
        let saves = overview_death_saves(record, self.live);
        let saves = saves.map(|saves| kit::fact::words("Death saves", [saves]));
        let condition =
            |line: &String| kit::text(Type::Small, colors().participant.condition, line.clone());
        let investigation = val(record, "passive_investigation");
        let speeds = record
            .definition
            .splat_stats
            .iter()
            .filter_map(|(key, stat)| {
                let mode = key
                    .strip_prefix("speed_")
                    .filter(|mode| *mode != "walking")?;
                Some(metric(
                    &crate::design::reader::human_label(mode),
                    feet(&stat.value),
                ))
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
            description(label, &names.join(", "))
        });
        let senses = character.senses.iter().map(|sense| {
            let distance = text(&sense["distance"]);
            let feet = distance
                .strip_suffix(" ft.")
                .map(|feet| format!("{feet} ft"));
            metric(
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
            .then(|| resource("Hit Dice", Some(count(left)), count(level)));
        let pools = record.definition.splat_resources.iter();
        let pools = pools
            .filter(|(_, pool)| !stat_block::is_slot(pool))
            .map(|(key, pool)| {
                resource(
                    &pool.name,
                    record.initial.resources.get(key).copied(),
                    pool.max,
                )
            });
        let resources: Vec<_> = dice.into_iter().chain(pools).collect();
        let proficiencies = character.proficiencies.iter().filter_map(|group| {
            let values = text(&group["values"]);
            (!values.is_empty()).then(|| description(text(&group["group"]), values))
        });
        let proficiencies: Vec<_> = proficiencies.collect();
        kit::v_flex()
            .mt(gap)
            .border_t(HAIRLINE_WIDTH)
            .border_color(colors().rule)
            .pt(XS)
            .child(two(initiative, metric("Speed", speed)))
            .child(two(proficiency, metric("Inspiration", inspired)))
            .children(saves.map(kit::secondary_text))
            .children(self.note.clone().map(kit::secondary_text))
            .children(self.conditions.iter().map(condition))
            .child(group("Defenses & senses"))
            .child(metric("Passive Investigation", investigation))
            .children(speeds)
            .children(defenses)
            .children(senses)
            .children((!resources.is_empty()).then(|| group("Resources left")))
            .children(resources)
            .children((!proficiencies.is_empty()).then(|| group("Proficiencies & languages")))
            .children(proficiencies)
    }
}

#[derive(Clone, Copy)]
enum Mark {
    Proficient,
    Expertise,
    Half,
    Advantage,
    Disadvantage,
}

impl Mark {
    const ALL: [Self; 5] = [
        Self::Proficient,
        Self::Expertise,
        Self::Half,
        Self::Advantage,
        Self::Disadvantage,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Proficient => "Proficient",
            Self::Expertise => "Expertise",
            Self::Half => "Half proficiency",
            Self::Advantage => "Advantage",
            Self::Disadvantage => "Disadvantage",
        }
    }

    fn symbol(self) -> gpui::Div {
        use icons::phosphor::{ARROW_DOWN, ARROW_UP};
        let c = colors();
        let color = c.participant.condition;
        let ring = || div().border(HAIRLINE_WIDTH).border_color(color);
        match self {
            Self::Proficient => div().size(LINE_GAP).rounded_full().bg(color),
            Self::Expertise => ring()
                .size(S + HAIRLINE_WIDTH)
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(XS).bg(color)),
            Self::Half => ring().size(LINE_GAP).rounded_full(),
            Self::Advantage => kit::icon(ARROW_UP, Type::Small, c.hp.temp),
            Self::Disadvantage => kit::icon(ARROW_DOWN, Type::Small, c.hp.bloodied),
        }
    }
}

fn marks(skill: &Check) -> [Option<Mark>; 3] {
    let trained = match (skill.expertise, skill.proficient, skill.half_proficient) {
        (true, ..) => Some(Mark::Expertise),
        (_, true, _) => Some(Mark::Proficient),
        (.., half) => half.then_some(Mark::Half),
    };
    [
        trained,
        skill.advantage.then_some(Mark::Advantage),
        skill.disadvantage.then_some(Mark::Disadvantage),
    ]
}

/// The usual ability is a reading aid. The roll uses the sheet's own modifier.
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

fn metric(label: &str, words: impl Into<SharedString>) -> gpui::Div {
    let words = kit::text(Type::Strong, colors().text, words).flex_none();
    kit::fact::score_line(&format!("{label}:"), words, px(320.))
}

fn resource(name: &str, left: Option<i64>, max: i64) -> gpui::Div {
    let marks = left.filter(|n| (1..=6).contains(&max) && (0..=max).contains(n));
    let marks = marks.map(|n| stat_block::pips(n, max, colors().accent));
    let words = crate::design::fraction(splat_party::party_bar::known(left), max);
    let words = kit::text(Type::Strong, colors().text, words);
    let left = kit::h_flex()
        .flex_none()
        .gap(XS)
        .children(marks)
        .child(words);
    kit::fact::score_line(&format!("{name}:"), left, px(320.))
}
