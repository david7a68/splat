//! The only writer of the run dock. Callers can read its state, never borrow it mutably.
use super::{AmountSource, Armed, Asking, Badge, HitOffer, Reroll, TargetSave};
use std::collections::BTreeMap;

#[derive(Default)]
#[cfg_attr(test, derive(Clone, Debug, PartialEq))]
pub(in crate::encounter_run) struct Dock(DockState);

#[derive(Default)]
#[cfg_attr(test, derive(Clone, Debug, PartialEq))]
pub(in crate::encounter_run) struct DockState {
    pub(super) action: Action,
    pub(in crate::encounter_run) reroll: Option<Reroll>,
    pub(in crate::encounter_run) saves: BTreeMap<usize, TargetSave>,
    pub(in crate::encounter_run) badges: BTreeMap<usize, Badge>,
    pub(in crate::encounter_run) amount: String,
    pub(in crate::encounter_run) amount_source: AmountSource,
    pub(in crate::encounter_run) amount_refused: Option<(String, String)>,
    pub(super) hit_offer: Option<HitOffer>,
}

#[derive(Default)]
#[cfg_attr(test, derive(Clone, Debug, PartialEq))]
pub(super) enum Action {
    #[default]
    Idle,
    Armed(Armed),
    Question(Armed, Asking, Menu),
}

#[cfg_attr(test, derive(Clone, Debug, PartialEq))]
pub(super) enum Menu {
    Pending,
    Shown,
}

pub(in crate::encounter_run) enum Move<'a> {
    Arm(Armed),
    Ask(Option<Asking>),
    TakeQuestion(&'a mut Option<Asking>),
    Show,
    Disarm,
    Finish,
    Turn,
    Edit(String),
    TakeAmount(&'a mut String),
    ClearAmount,
    Refuse(String),
    Applied,
    TargetsChanged {
        fresh: bool,
    },
    Copy(i64),
    ForgetCopy,
    Offer(HitOffer),
    Withdraw,
    TakeOffer(i64),
    Defended(i64),
    Aim,
    Amount(String),
    Badge(usize, Badge),
    KeepReroll(&'a mut Option<Reroll>),
    TakeReroll(&'a mut Option<Reroll>),
    SpentInspiration,
    Cast,
    RemoveTarget(usize),
    SaveTargets {
        conditional: Option<&'a [usize]>,
    },
    LeaveSave,
    Save(usize, TargetSave),
    NoDamage(&'a [usize]),
    SaveDamage {
        targets: &'a [usize],
        total: i64,
        kinds: &'a [(i64, Option<String>)],
    },
    SaveAmount(i64),
    Resume {
        armed: Armed,
        saves: BTreeMap<usize, TargetSave>,
        badges: BTreeMap<usize, Badge>,
        amount: String,
        source: AmountSource,
    },
    Prune(usize),
    ReviewSync,
}

// A shared view lets the run read the fields without a mutable path around step.
impl std::ops::Deref for Dock {
    type Target = DockState;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Dock {
    #[cfg(test)]
    pub(super) fn seeded(state: DockState) -> Self {
        Self(state)
    }

    /// Only Show returns true, once per question. A take transfers its value to the caller.
    pub(in crate::encounter_run) fn step(&mut self, change: Move<'_>) -> bool {
        let dock = &mut self.0;
        let armed = match &mut dock.action {
            Action::Idle => None,
            Action::Armed(a) | Action::Question(a, ..) => Some(a),
        };
        // A defence amount belongs to the damage roll that supplied its types.
        if matches!(
            change,
            Move::SaveDamage { .. }
                | Move::SaveTargets {
                    conditional: Some(_)
                }
        ) || matches!(&change, Move::Edit(words) if *words != dock.amount)
        {
            for save in dock.saves.values_mut() {
                if matches!(save.share, super::Share::Defended(_)) {
                    save.share = super::Share::Full;
                }
            }
        }
        match change {
            Move::Arm(a) => {
                dock.action = Action::Armed(a);
                dock.reroll = None;
                dock.saves.clear();
                dock.badges.clear();
            }
            Move::Ask(_) | Move::TakeQuestion(_) => {
                let (action, previous) = match std::mem::take(&mut dock.action) {
                    Action::Question(a, q, _) => (Action::Armed(a), Some(q)),
                    other => (other, None),
                };
                dock.action = match (change, action) {
                    (Move::Ask(Some(q)), Action::Armed(a)) => Action::Question(a, q, Menu::Pending),
                    (Move::TakeQuestion(out), action) => {
                        *out = previous;
                        action
                    }
                    (_, action) => action,
                };
            }
            Move::Show => {
                if let Action::Question(_, _, menu @ Menu::Pending) = &mut dock.action {
                    *menu = Menu::Shown;
                    return true;
                }
            }
            Move::Disarm => {
                dock.action = Action::Idle;
                dock.hit_offer = None;
            }
            Move::Finish | Move::Turn => {
                // A turn spends the whole dock. Apply keeps the results on the rows.
                dock.action = Action::Idle;
                dock.saves.clear();
                dock.hit_offer = None;
                dock.amount.clear();
                dock.amount_source = AmountSource::Action;
                if matches!(change, Move::Turn) {
                    dock.reroll = None;
                    dock.badges.clear();
                    dock.amount_refused = None;
                }
            }
            Move::Edit(words) => {
                if dock.amount != words {
                    dock.amount = words;
                    dock.amount_refused = None;
                    dock.amount_source = AmountSource::Typed;
                    dock.hit_offer = None;
                }
            }
            Move::TakeAmount(out) => *out = std::mem::take(&mut dock.amount),
            Move::ClearAmount => dock.amount.clear(),
            Move::Refuse(reason) => dock.amount_refused = Some((dock.amount.clone(), reason)),
            Move::Applied => {
                dock.amount_refused = None;
                dock.amount.clear();
            }
            Move::TargetsChanged { fresh } => {
                dock.amount_refused = None;
                if fresh || dock.amount_source != AmountSource::Typed {
                    dock.amount.clear();
                }
            }
            Move::Copy(total) | Move::TakeOffer(total) | Move::Defended(total) => {
                dock.amount = total.to_string();
                dock.amount_source = if matches!(change, Move::Copy(_)) {
                    AmountSource::Copied
                } else {
                    AmountSource::Action
                };
                if matches!(change, Move::Defended(_)) {
                    dock.amount_refused = None;
                }
                dock.hit_offer = None;
            }
            Move::ForgetCopy => {
                if dock.amount_source == AmountSource::Copied {
                    dock.amount.clear();
                    dock.amount_source = AmountSource::Action;
                }
            }
            Move::Offer(offer) => {
                dock.amount.clear();
                dock.hit_offer = Some(offer);
            }
            Move::Withdraw => dock.hit_offer = None,
            Move::Aim => {
                dock.hit_offer = None;
                dock.amount.clear();
                dock.amount_source = AmountSource::Action;
                dock.amount_refused = None;
            }
            Move::Amount(words) => dock.amount = words,
            Move::Badge(row, badge) => {
                dock.badges.insert(row, badge);
            }
            Move::KeepReroll(kept) => dock.reroll = kept.take(),
            Move::TakeReroll(out) => *out = dock.reroll.take(),
            Move::SpentInspiration => {
                if let Some(a) = armed {
                    a.inspired = false;
                }
            }
            Move::Cast => {
                if let Some(a) = armed {
                    a.concentration = Some(super::Concentration::Cast);
                }
            }
            Move::RemoveTarget(row) => {
                dock.amount_refused = None;
                dock.saves.remove(&row);
                dock.badges.remove(&row);
                dock.hit_offer = None;
            }
            Move::SaveTargets { .. } | Move::LeaveSave => {
                if dock.reroll.as_ref().is_some_and(|kept| kept.save.is_some()) {
                    dock.reroll = None;
                }
                if let Some(a) = armed {
                    if matches!(change, Move::LeaveSave) {
                        dock.saves.clear();
                    }
                    if !matches!(change, Move::SaveTargets { conditional: None })
                        && a.damage.take().is_some()
                    {
                        if dock.amount_source == AmountSource::Action {
                            dock.amount.clear();
                        }
                        if let Move::SaveTargets {
                            conditional: Some(rows),
                        } = change
                        {
                            for row in rows {
                                dock.badges.remove(row);
                            }
                        }
                    }
                }
            }
            Move::Save(row, save) => {
                dock.amount_refused = None;
                dock.saves.insert(row, save);
            }
            Move::NoDamage(rows) => {
                dock.amount.clear();
                dock.reroll = None;
                if let Some(a) = armed {
                    a.damage = None;
                }
                for &row in rows {
                    dock.badges
                        .insert(row, "No damage · see the text".to_owned().into());
                }
            }
            Move::SaveDamage {
                targets,
                total,
                kinds,
            } => {
                dock.amount_source = AmountSource::Action;
                for row in targets {
                    dock.badges.remove(row);
                }
                if let Some(a) = armed {
                    a.damage = Some(total.max(0));
                    a.kinds = kinds.to_vec();
                }
            }
            Move::SaveAmount(amount) => {
                // A change of targets or marks may refresh only our own roll.
                if dock.amount_source == AmountSource::Action {
                    dock.amount = amount.to_string();
                }
            }
            Move::Resume {
                armed,
                saves,
                badges,
                amount,
                source,
            } => {
                dock.action = Action::Armed(armed);
                dock.reroll = None;
                dock.hit_offer = None;
                dock.badges = badges;
                dock.saves = saves;
                dock.amount = amount;
                dock.amount_source = source;
            }
            Move::Prune(rows) => {
                if dock
                    .reroll
                    .as_ref()
                    .is_some_and(|kept| kept.actor >= rows || kept.shown >= rows)
                {
                    dock.reroll = None;
                }
                dock.badges.retain(|row, _| *row < rows);
                dock.saves.retain(|row, _| *row < rows);
            }
            Move::ReviewSync => {
                dock.amount.clear();
                dock.saves.clear();
                dock.reroll = None;
            }
        }
        false
    }
}
