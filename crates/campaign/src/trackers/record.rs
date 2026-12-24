//! Check a tracker act against the current ledger before it writes.
use super::*;
use ledger::{Delta, ValueChange};
use splat_content::dice::Random;

/// A quick action by what it is, never by its place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionRef {
    pub tracker: String,
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    pub label: String,
    pub does: Does,
}

impl ActionRef {
    pub fn of(tracker: &str, line: Option<&str>, quick: &Quick) -> Self {
        Self {
            tracker: tracker.to_owned(),
            line: line.map(str::to_owned),
            label: quick.label.clone(),
            does: quick.does.clone(),
        }
    }

    pub fn button_words(&self, asks: bool) -> String {
        format!("{}{}", self.words(), if asks { "…" } else { "" })
    }

    pub fn words(&self) -> String {
        match &self.line {
            Some(line) => format!("{}: {line}", self.label),
            None => self.label.clone(),
        }
    }
}

pub fn find_quick<'d>(def: &'d Definition, action: &ActionRef) -> Option<&'d Quick> {
    let mut quick = def.quick.iter();
    quick.find(|quick| quick.label == action.label && quick.does == action.does)
}

/// `drawn` is the notice as the row that offered the act showed it.
pub enum Act<'a> {
    Press {
        action: &'a ActionRef,
        asked: Option<i64>,
    },
    Roll {
        drawn: &'a Notice,
        table: &'a str,
        typed: Option<i64>,
    },
    Done {
        drawn: &'a Notice,
        ticked: &'a [bool],
    },
    Dismiss {
        drawn: &'a Notice,
    },
    DismissAll {
        drawn: &'a Notice,
    },
    Set {
        key: &'a str,
        instance: Option<&'a str>,
        value: i64,
    },
}

const NOTE: &str = "Check the house rule note.";

fn when<T>(held: Option<T>, else_words: &str) -> Result<T, String> {
    held.ok_or_else(|| else_words.to_owned())
}

struct Record<'a> {
    rules: &'a Rules,
    state: State,
    values: HashMap<Line, i64>,
    new_id: fn() -> Uuid,
}

impl Act<'_> {
    pub fn build(
        self,
        rules: &Rules,
        ledger: &Ledger,
        today: &Today,
        session: Option<Uuid>,
        new_id: fn() -> Uuid,
    ) -> Result<(Op, Option<NoticePress>), String> {
        let mut record = Record {
            rules,
            state: replay(rules, ledger, today),
            values: HashMap::new(),
            new_id,
        };
        let mut entries: Vec<Entry> = record.actions(self)?.into_iter().map(Into::into).collect();
        let id = |kind| format!("{kind}-{}", &new_id().simple().to_string()[24..]);
        let press = (entries.len() > 1).then(|| id("u"));
        for entry in &mut entries {
            entry.id = id("c");
            entry.press.clone_from(&press);
            entry.session = session;
        }
        // Keep the actual turn read from disk, which can differ from the row on screen.
        let notice = record.state.notice_press(rules, &entries)?;
        Ok((Op::Append(entries), notice))
    }
}

fn roll_dice(dice: &str, new_id: fn() -> Uuid) -> Option<(i64, String)> {
    let mut random = Random::seeded(new_id().as_u128() as u64);
    let roll = Dice::parse(dice).ok()?.roll(&mut random, false).ok()?;
    let faces: Vec<String> = roll.dice.iter().map(ToString::to_string).collect();
    Some((roll.total, format!("{dice}: [{}]", faces.join(", "))))
}

pub fn roll_range(rules: &Rules, key: &str) -> Option<(i64, i64)> {
    let table = rules.tables.as_ref()?.table(key)?;
    Dice::parse(&table.dice).ok().map(|dice| dice.range())
}

impl<'a> Record<'a> {
    fn actions(&mut self, act: Act<'_>) -> Result<Vec<Action>, String> {
        let rules = self.rules;
        let ended = |notice, act| Action::Notice { notice, act };
        Ok(match act {
            Act::Press { action, asked } => {
                let (key, instance) = (action.tracker.as_str(), action.line.as_deref());
                let def = self.tracker(key, instance)?;
                let quick = when(find_quick(def, action), RULES_CHANGED)?;
                let (changes, table) = quick.does.parts();
                let mut done = Vec::new();
                for change in &changes {
                    done.push(self.change(key, instance, change, Some(&action.label), asked)?);
                }
                if let Some(table) = table {
                    let (dice, _, row) = self.table(table, None)?;
                    done[0].roll = Some(dice);
                    done[0].row = Some(row);
                }
                done.into_iter().map(Action::Change).collect()
            }
            Act::Set {
                key,
                instance,
                value,
            } => {
                self.tracker(key, instance)?;
                let change = Change {
                    tracker: None,
                    instance: None,
                    add: None,
                    set: Some(value),
                };
                vec![Action::Change(
                    self.change(key, instance, &change, None, None)?,
                )]
            }
            Act::Roll {
                drawn,
                table,
                typed,
            } => {
                let open = self.open(drawn)?;
                let name = open.next_name(rules, table)?;
                if typed.is_some() && open.turn(table) != drawn.turn(table) {
                    return Err(LEDGER_CHANGED.into());
                }
                let (_, value, row) = self.table(table, typed)?;
                let roll = TableRoll {
                    table: table.to_owned(),
                    name,
                    value,
                    row,
                };
                vec![ended(open.id, NoticeAct::Roll(roll))]
            }
            Act::Done { drawn, ticked } => {
                let open = self.open(drawn)?;
                let mark = when(mark_of(rules, &open), RULES_CHANGED)?;
                if mark.changes.len() != ticked.len() {
                    return Err(RULES_CHANGED.into());
                }
                let why = format!("{} done", open.name(rules));
                let mut done = Vec::new();
                for (change, _) in mark.changes.iter().zip(ticked).filter(|(_, on)| **on) {
                    let instance = open.instance.as_deref();
                    let change = self.change(&open.key, instance, change, Some(&why), None)?;
                    done.push(Action::Change(change));
                }
                done.push(ended(open.id, NoticeAct::Done));
                done
            }
            Act::Dismiss { drawn } => vec![ended(self.open(drawn)?.id, NoticeAct::Dismissed)],
            Act::DismissAll { drawn } => {
                let open = self.open(drawn)?;
                if open.days != drawn.days {
                    return Err(DAY_CHANGED.into());
                }
                let day = |&day| {
                    let mark = open.key.clone();
                    ended(NoticeRef::Day { mark, day }, NoticeAct::Dismissed)
                };
                open.days.iter().map(day).collect()
            }
        })
    }

    fn tracker(&self, key: &str, pressed: Option<&str>) -> Result<&'a Definition, String> {
        let def = self.rules.def(key);
        let def = def.ok_or_else(|| format!("No tracker in play has the key “{key}”. {NOTE}"))?;
        let held = pressed.is_none() || def.has_line(pressed);
        when(held.then_some(def), RULES_CHANGED)
    }

    fn open(&self, drawn: &Notice) -> Result<Notice, String> {
        if drawn.id.change().is_none() && self.state.clock_not_read.is_some() {
            return Err("The Timeline cannot be read, so the campaign day is not known.".into());
        }
        let same = |open: &&Notice| {
            (&open.id, &open.key, &open.instance) == (&drawn.id, &drawn.key, &drawn.instance)
        };
        when(self.state.due.iter().find(same).cloned(), LEDGER_CHANGED)
    }

    fn table(&self, key: &str, typed: Option<i64>) -> Result<(String, i64, String), String> {
        let cannot = || format!("The roll table “{key}” cannot be rolled. {NOTE}");
        let table = self.rules.tables.as_ref().and_then(|t| t.table(key));
        let table = table
            .filter(|table| table.fault().is_none())
            .ok_or_else(cannot)?;
        let (total, dice) = match typed {
            Some(total) => (total, String::new()),
            None => roll_dice(&table.dice, self.new_id).ok_or_else(cannot)?,
        };
        let (low, high) = roll_range(self.rules, key).ok_or_else(cannot)?;
        let mut rows = table.rows.iter().filter(|_| (low..=high).contains(&total));
        let row = rows.find(|row| (row.min..=row.max).contains(&total));
        let row =
            row.ok_or_else(|| format!("The roll table “{key}” has no row for {total}. {NOTE}"))?;
        Ok((dice, total, row.text.clone()))
    }

    /// It uses the pressed line unless it names another, and counts from the value left so far.
    fn change(
        &mut self,
        key: &str,
        instance: Option<&str>,
        change: &Change,
        why: Option<&str>,
        asked: Option<i64>,
    ) -> Result<ValueChange, String> {
        let key = change.tracker.as_deref().unwrap_or(key);
        let target = self.tracker(key, None)?;
        let name = &target.name;
        let instance = change.instance.as_deref().or(instance);
        let instance = instance.filter(|_| !target.per.is_empty());
        if !target.has_line(instance) {
            return Err(match instance {
                Some(line) => format!("{name} has no line for {line}. {NOTE}"),
                None => RULES_CHANGED.into(),
            });
        }
        let line = (key.to_owned(), instance.map(str::to_owned));
        let before = self.values.get(&line).copied();
        let before = before.unwrap_or_else(|| self.state.value(self.rules, key, instance));
        let bad_amount = || format!("{name} cannot use this amount. {NOTE}");
        let number = |value| i32::try_from(value).map_err(|_| bad_amount());
        let mut roll = None;
        let amount = if let Some(set) = change.set {
            Delta::Set {
                set: number(set)?,
                was: Some(before),
            }
        } else {
            let add = change.add.as_ref().and_then(|add| add.read().ok());
            let add = match add.ok_or_else(bad_amount)? {
                Add::Number(n) => n,
                Add::Dice(dice) => {
                    let (total, faces) = roll_dice(dice, self.new_id).ok_or_else(bad_amount)?;
                    roll = Some(faces);
                    total
                }
                Add::Ask { minus } => {
                    let typed = when(asked, "Type a whole number.")?;
                    if minus { typed.saturating_neg() } else { typed }
                }
            };
            Delta::Add { add: number(add)? }
        };
        let after = amount.value_after(before).ok_or_else(bad_amount)?;
        if let Some(min) = target.min.filter(|min| after < *min && after < before) {
            return Err(format!("{name} cannot go below {min}."));
        }
        self.values.insert(line.clone(), after);
        Ok(ValueChange {
            tracker: line.0,
            instance: line.1,
            amount,
            why: why.map(str::to_owned),
            roll,
            row: None,
        })
    }
}

impl Notice {
    fn turn(&self, table: &str) -> usize {
        self.rolls.iter().filter(|roll| roll.table == table).count()
    }

    fn next_name(&self, rules: &Rules, table: &str) -> Result<Option<String>, String> {
        let mark = when(mark_of(rules, self), RULES_CHANGED)?;
        let marked = mark.tables.iter().find(|marked| marked.key() == table);
        let names = when(marked, RULES_CHANGED)?.names();
        if names.is_empty() {
            return Ok(None);
        }
        when(
            names.get(self.turn(table)).cloned(),
            "Each name has its roll.",
        )
        .map(Some)
    }
}

/// The notice's owner and the turn on its table. The entry holds the notice ID and the name.
#[derive(Debug, PartialEq)]
pub struct NoticePress {
    key: String,
    instance: Option<String>,
    turn: Option<usize>,
}

impl State {
    pub fn notice_press(
        &self,
        rules: &Rules,
        entries: &[Entry],
    ) -> Result<Option<NoticePress>, String> {
        let mut notices = entries.iter().filter_map(Entry::notice);
        let Some(id) = notices.next() else {
            return Ok(None);
        };
        let open = when(self.due.iter().find(|due| &due.id == id), LEDGER_CHANGED)?;
        let turn = if let Action::Notice {
            act: NoticeAct::Roll(roll),
            ..
        } = &entries[0].action
        {
            if open.next_name(rules, &roll.table)? != roll.name {
                return Err(LEDGER_CHANGED.into());
            }
            Some(open.turn(&roll.table))
        } else {
            // Dismiss all can cover several days. A later new day is a separate notice.
            for (at, notice) in notices.enumerate() {
                let NoticeRef::Day { day, .. } = notice else {
                    return Err(LEDGER_CHANGED.into());
                };
                if open.days.get(at + 1) != Some(day) {
                    return Err(DAY_CHANGED.into());
                }
            }
            None
        };
        Ok(Some(NoticePress {
            key: open.key.clone(),
            instance: open.instance.clone(),
            turn,
        }))
    }
}
