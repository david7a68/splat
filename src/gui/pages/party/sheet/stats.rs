//! The selected sheet's persistent checks, saves, skills and field notes.
//! Combat comparisons live on the ribbon. The Stat block owns spell slots.
use super::*;
use crate::gui::theme::{HAIRLINE_WIDTH, LINE_GAP};
use gpui::Pixels;

const SCORE: Pixels = px(42.);
const CHECK: Pixels = px(44.);
const SAVE: Pixels = px(36.);
const BONUS: Pixels = px(32.);

pub(super) fn panel(
    root: &SplatRoot,
    record: &EntitySnapshot,
    live: Option<&LiveValues>,
    room: Pixels,
    compact: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let stacked = room < px(360.);
    let wide = room >= px(520.);
    let gap = if wide { L } else { M };
    let pitch = if compact {
        MIN_TARGET
    } else if wide {
        Density::Scan.row()
    } else {
        Density::Read.row()
    };
    let skill_width = (room - gap) * 0.44;
    let left = kit::v_flex()
        .when(!stacked, |col| col.flex_1())
        .min_w_0()
        .child(abilities(record, pitch, !stacked && room < px(410.)))
        .child(facts(root, record, live, compact));
    let right = skills(root, record, pitch, stacked || skill_width >= px(190.), cx)
        .when(!stacked, |col| col.w(skill_width).flex_none());
    let selection = id(format!("party-stats-{}", record.definition.splat_id));
    kit::target(
        kit::flex_row()
            .relative()
            .when(stacked, |panel| panel.flex_col())
            .gap(gap)
            .child(kit::markdown::select::entry(selection, None))
            .child(left)
            .child(right)
            .child(kit::markdown::select::end()),
        "party-stats",
    )
    .into_any_element()
}

fn cell(width: Pixels, contents: impl IntoElement) -> gpui::Div {
    kit::h_flex()
        .w(width)
        .flex_none()
        .justify_center()
        .child(contents)
}

fn heading(title: &'static str, pitch: Pixels) -> gpui::Div {
    kit::h_flex()
        .min_h(pitch)
        .border_b(HAIRLINE_WIDTH)
        .border_color(colors().rule)
        .child(div().flex_1().child(kit::label(title, 0)))
}

fn abilities(record: &EntitySnapshot, pitch: Pixels, narrow: bool) -> gpui::Div {
    let header = heading("Ability", pitch)
        .child(cell(SCORE, kit::label("Score", 0)))
        .child(cell(CHECK, kit::label("Check", 0)))
        .child(cell(SAVE, kit::label("Save", 0)));
    let rows = ABILITIES.iter().map(|&ability| {
        let name = crate::design::reader::human_label(ability);
        let score = val(record, ability);
        let detail = kit::fact::tile_label(&name, &score);
        let label = kit::h_flex()
            .child(
                kit::text(
                    if narrow { Type::Small } else { Type::Body },
                    colors().text,
                    name,
                )
                .flex_1()
                .min_w_0(),
            )
            .child(kit::target(
                cell(SCORE, kit::body_text(score)),
                format!("party-score-{ability}"),
            ));
        let check = row_roll(
            record,
            format!("party-check-{ability}"),
            record
                .stat(&format!("{ability}_modifier"))
                .map(|bonus| (bonus, d20(D20::Check, bonus, ability))),
            label,
            detail,
            CHECK,
        );
        let save = record.stat(&format!("{ability}_save")).map_or_else(
            || kit::body_text("—").into_any_element(),
            |bonus| {
                kit::RollNumber::new(
                    id(format!("party-save-{ability}")),
                    crate::design::signed(bonus),
                    Type::Numeral,
                    d20(D20::Save, bonus, ability),
                    RollSource::sheet(record),
                )
                .into_any_element()
            },
        );
        kit::target(
            kit::h_flex()
                .min_h(pitch)
                .child(div().flex_1().min_w_0().child(check))
                .child(cell(SAVE, save)),
            format!("party-ability-{ability}"),
        )
    });
    kit::v_flex().child(header).children(rows)
}

/// A missing bonus keeps the score, name and other fields on the same grid.
fn row_roll(
    record: &EntitySnapshot,
    key: String,
    roll: Option<(i64, RollLink)>,
    label: gpui::Div,
    detail: String,
    column: Pixels,
) -> AnyElement {
    match roll {
        Some((bonus, link)) => kit::RollNumber::new(
            id(key),
            crate::design::signed(bonus),
            Type::Numeral,
            link,
            RollSource::sheet(record),
        )
        .row(label, detail, column)
        .into_any_element(),
        None => kit::h_flex()
            .min_h(MIN_TARGET)
            .child(label.flex_1().min_w_0())
            .child(cell(column, kit::body_text("—")))
            .into_any_element(),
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
        let c = colors();
        let dot = div().size(LINE_GAP).bg(c.participant.condition);
        match self {
            Self::Proficient => dot.rounded_full(),
            Self::Expertise => div()
                .size(S + HAIRLINE_WIDTH)
                .border(HAIRLINE_WIDTH)
                .border_color(c.participant.condition)
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(XS).bg(c.participant.condition)),
            Self::Half => div()
                .size(LINE_GAP)
                .rounded_full()
                .border(HAIRLINE_WIDTH)
                .border_color(c.participant.condition),
            Self::Advantage => kit::icon(icons::phosphor::ARROW_UP, Type::Small, c.hp.temp),
            Self::Disadvantage => {
                kit::icon(icons::phosphor::ARROW_DOWN, Type::Small, c.hp.bloodied)
            }
        }
    }
}

fn marks(skill: &splat_character::character::Check) -> [Option<Mark>; 3] {
    use Mark::*;
    let trained = if skill.expertise {
        Some(Expertise)
    } else if skill.proficient {
        Some(Proficient)
    } else {
        skill.half_proficient.then_some(Half)
    };
    [
        trained,
        skill.advantage.then_some(Advantage),
        skill.disadvantage.then_some(Disadvantage),
    ]
}

pub(super) fn run_marks(skill: &splat_character::character::Check) -> Option<String> {
    let labels = marks(skill)
        .into_iter()
        .flatten()
        .map(|mark| match mark {
            Mark::Half => "Half",
            other => other.label(),
        })
        .collect::<Vec<_>>();
    (!labels.is_empty()).then(|| labels.join(" · "))
}

fn skills(
    root: &SplatRoot,
    record: &EntitySnapshot,
    pitch: Pixels,
    show_ability: bool,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    use Mark::*;
    const KEY: &str = "party-skill-key";
    let open = root.pages.party.open.contains(KEY);
    let header = heading("Skills", pitch)
        .gap(XS)
        .child(Proficient.symbol())
        .child(
            Link::new(KEY, if open { "Hide key" } else { "Proficient" })
                .small()
                .name("Skill marks")
                .hint("Show or hide the skill key")
                .on_click(kit::clicked(cx, move |root| {
                    let opened = &mut root.pages.party.open;
                    if open {
                        opened.remove(KEY);
                    } else {
                        opened.insert(KEY.to_owned());
                    }
                })),
        );
    let rows = skill_order(record)
        .into_iter()
        .enumerate()
        .map(|(row, at)| {
            let skill = &record.character.skills[at];
            let symbols = marks(skill);
            let marks = symbols
                .into_iter()
                .flatten()
                .map(Mark::label)
                .collect::<Vec<_>>()
                .join(" · ");
            let label = kit::h_flex()
                .child(cell(M, div().children(symbols[0].map(Mark::symbol))))
                .child(kit::body_text(skill.name.clone()).flex_1().min_w_0())
                .children(symbols.into_iter().skip(1).flatten().map(Mark::symbol))
                .when(show_ability, |line| {
                    line.child(kit::secondary_text(skill_ability(&skill.name)))
                });
            let roll = row_roll(
                record,
                format!("party-skill-{at}"),
                record
                    .stat(&skill.stat)
                    .map(|bonus| (bonus, d20(D20::Skill, bonus, &skill.name))),
                label,
                marks,
                BONUS,
            );
            kit::target(
                kit::h_flex()
                    .relative()
                    .min_h(pitch)
                    .when(row > 0 && row % 3 == 0, |r| {
                        r.child(kit::rule().absolute().top_0())
                    })
                    .child(roll),
                format!("party-skill-row-{at}"),
            )
        });
    kit::v_flex()
        .child(header)
        .when(open, |col| {
            col.child(
                kit::v_flex()
                    .py(XS)
                    .children(
                        [Proficient, Expertise, Half, Advantage, Disadvantage].map(|mark| {
                            kit::h_flex()
                                .gap(XS)
                                .child(cell(M, mark.symbol()))
                                .child(kit::secondary_text(mark.label()))
                        }),
                    )
                    .child(kit::secondary_text(
                        "Hold Shift for advantage or Ctrl for disadvantage.",
                    )),
            )
        })
        .children(rows)
}

/// The usual ability is a reading aid. Always roll the modifier supplied by the sheet.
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
    kit::fact::score_line(
        &format!("{label}:"),
        kit::text(Type::Strong, colors().text, words).flex_none(),
        px(320.),
    )
}

fn resource(name: &str, left: Option<i64>, max: i64) -> gpui::Div {
    let marks = left.filter(|n| (1..=6).contains(&max) && (0..=max).contains(n));
    let text = crate::design::fraction(splat_party::party_bar::known(left), max);
    kit::fact::score_line(
        &format!("{name}:"),
        kit::h_flex()
            .flex_none()
            .gap(XS)
            .children(marks.map(|n| super::stat_block::pips(n, max)))
            .child(kit::text(Type::Strong, colors().text, text)),
        px(320.),
    )
}

fn facts(
    root: &SplatRoot,
    record: &EntitySnapshot,
    live: Option<&LiveValues>,
    compact: bool,
) -> gpui::Div {
    let gap = if compact { XS } else { M };
    let two = |a: gpui::Div, b: gpui::Div| {
        kit::h_flex()
            .gap(S)
            .child(a.flex_1().min_w_0())
            .child(b.flex_1().min_w_0())
    };
    let mut col = kit::v_flex()
        .mt(gap)
        .border_t(HAIRLINE_WIDTH)
        .border_color(colors().rule)
        .pt(XS)
        .child(two(
            metric("Initiative", signed(record, "initiative")),
            metric(
                "Speed",
                record
                    .stat("speed_walking")
                    .map_or_else(|| "—".into(), |v| format!("{v} ft")),
            ),
        ))
        .child(two(
            metric("Proficiency", signed(record, "proficiency_bonus")),
            metric(
                "Inspiration",
                if record.initial.inspiration {
                    "Yes"
                } else {
                    "No"
                },
            ),
        ));
    if let Some(saves) = overview_death_saves(record, live) {
        col = col.child(kit::secondary_text(kit::fact::words(
            "Death saves",
            [saves],
        )));
    }
    if let Some(source) = root
        .app
        .party
        .hp_source(record.definition.splat_id, record.stat("max_hp"))
    {
        col = col.child(kit::secondary_text(format!(
            "HP from {source}. Sync shows the D&D Beyond sheet."
        )));
    }
    let conditions = live.map_or_else(
        || splat_party::party::sheet_conditions(record),
        |values| values.conditions.iter().map(|c| c.words()).collect(),
    );
    if !conditions.is_empty() {
        col = col.child(kit::text(
            Type::Small,
            colors().hp.bloodied,
            kit::fact::words("Conditions", conditions),
        ));
    }
    let group = |title| {
        kit::label(title, 0)
            .mt(gap)
            .pb(XS)
            .border_b(HAIRLINE_WIDTH)
            .border_color(colors().hairline)
    };
    col = col.child(group("Defenses & senses")).child(metric(
        "Passive Investigation",
        val(record, "passive_investigation"),
    ));
    for (key, stat) in &record.definition.splat_stats {
        if let Some(mode) = key.strip_prefix("speed_").filter(|mode| *mode != "walking") {
            col = col.child(metric(
                &crate::design::reader::human_label(mode),
                format!("{} ft", stat.value),
            ));
        }
    }
    let character = &record.character;
    let description = |name: &str, value: &str| {
        if compact {
            kit::text(Type::Small, colors().text, kit::fact::words(name, [value]))
        } else {
            kit::fact::fact_line(name, [value])
        }
    };
    for (label, values) in [
        ("Resistance", &character.resistances),
        ("Immunity", &character.immunities),
        ("Vulnerability", &character.vulnerabilities),
    ] {
        if !values.is_empty() {
            let names = values
                .iter()
                .map(|v| text(&v["name"]))
                .collect::<Vec<_>>()
                .join(", ");
            col = col.child(description(label, &names));
        }
    }
    for sense in &character.senses {
        let distance = text(&sense["distance"]);
        let distance = distance
            .strip_suffix(" ft.")
            .map_or_else(|| distance.to_owned(), |d| format!("{d} ft"));
        col = col.child(metric(text(&sense["name"]), distance));
    }
    let level = character.level;
    let dice = i64::try_from(level)
        .ok()
        .filter(|&n| n > 0 && !record.initial.hit_dice_spent.is_empty());
    let mut pools = record
        .definition
        .splat_resources
        .iter()
        .filter(|(_, pool)| !super::stat_block::is_slot(pool))
        .peekable();
    if dice.is_some() || pools.peek().is_some() {
        col = col.child(group("Resources left"));
    }
    if let Some(max) = dice {
        let left = record
            .initial
            .hit_dice_spent
            .values()
            .fold(level, |left, used| left.saturating_sub(*used));
        col = col.child(resource("Hit Dice", i64::try_from(left).ok(), max));
    }
    for (key, pool) in pools {
        col = col.child(resource(
            &pool.name,
            record.initial.resources.get(key).copied(),
            pool.max,
        ));
    }
    if !character.proficiencies.is_empty() {
        col = col.child(group("Proficiencies & languages"));
    }
    for group in &character.proficiencies {
        let values = text(&group["values"]);
        if !values.is_empty() {
            col = col.child(description(text(&group["group"]), values));
        }
    }
    col
}
