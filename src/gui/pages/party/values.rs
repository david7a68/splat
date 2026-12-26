//! The values of a linked sheet that the DM changes where they stand. A press opens the numbers,
//! or says who holds them now ([`Party::hold`]).
//!
//! [`Party::hold`]: splat_party::party::Party::hold
use super::sync_editor::{self, Host, LABEL};
use crate::encounter_run::RowFocus;
use crate::gui::SplatRoot;
use crate::gui::kit::{self, Button, Link, MenuButton, Stepper, stepper};
use crate::gui::theme::{Density, S, XS};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    WeakEntity, Window, div, px,
};
use splat_party::combat_sync::editor::{Field, SheetValue};
use splat_party::members::Member;
use splat_party::party::{CurrentHp, Health, Hold, Party, SheetOwner, Wait, record_age};
use uuid::Uuid;

const WIDTH: Pixels = px(440.);
const STATE: &str = "party-sheet-state";
const FIGHT_HOLDS: &str = "The open fight holds these values.";
const CHANGE: &str = "to change these values.";
const SYNC_ON: &str = "Turn on Combat sync";
const AMOUNTS: &str = "Type −9 or +5 to change the number by that much.";

pub(super) struct Values<'a> {
    party: &'a Party,
    root: WeakEntity<SplatRoot>,
    owner: SheetOwner,
    /// A press on Inspiration changes it at once.
    inspired: Option<bool>,
}

impl<'a> Values<'a> {
    /// The values of the open sheet.
    pub fn new(root: &'a SplatRoot, cx: &Context<SplatRoot>) -> Option<Self> {
        let party = &root.app.party;
        let owner = party.selected_owner()?;
        let ours = party.hold_of(owner, &SheetValue::Inspiration) == Hold::Sheet;
        let inspired = ours
            .then(|| party.combat()?.value(&Field::Inspiration))
            .flatten();
        Some(Self {
            party,
            root: cx.weak_entity(),
            owner,
            inspired: inspired.map(|on| on != 0),
        })
    }

    pub fn on(
        &self,
        value: SheetValue,
        name: impl Into<SharedString>,
        shown: impl IntoElement,
    ) -> AnyElement {
        let id = ElementId::Name(format!("party-value-{}-{value:?}", self.owner.character).into());
        let trigger = kit::Value::new((id.clone(), "value"), name, shown);
        let trigger = trigger.waits(self.waits(&value));
        let (root, owner) = (self.root.clone(), self.owner);
        if let (SheetValue::Inspiration, Some(on)) = (&value, self.inspired) {
            let trigger = trigger.on_click(move |_, _, cx| {
                let _ = root.update(cx, |root, cx| {
                    let party = &mut root.app.party;
                    party.set_value(owner, &Field::Inspiration, (!on).into());
                    party.end_edit();
                    cx.notify();
                });
            });
            return trigger.into_any_element();
        }
        MenuButton::value(id, trigger, move |window, cx| {
            let layer = root.update(cx, |root, cx| {
                layer(root, owner, &value, window, cx).into_any_element()
            });
            layer.unwrap_or_else(|_| div().into_any_element())
        })
        .into_any_element()
    }

    /// Why nobody can change the value. A sheet that Splat reads now can change in a moment.
    fn waits(&self, value: &SheetValue) -> Option<SharedString> {
        let Hold::Nobody(wait) = self.party.hold_of(self.owner, value) else {
            return None;
        };
        Some(match wait {
            Wait::Offline => format!("{} {CHANGE}", super::CONNECT).into(),
            Wait::SyncOff => format!("{SYNC_ON} {CHANGE}").into(),
            Wait::Fixed(words) => words.into(),
            Wait::Reading => return None,
        })
    }
}

/// The HP of a character made by hand. A press changes it.
pub(super) fn of_hand(
    root: &SplatRoot,
    member: &Member,
    cx: &Context<SplatRoot>,
) -> Option<AnyElement> {
    let now = root.app.party.by_hand_hp(&root.pages.party.fight, member);
    now.max?;
    let (member, entity) = (member.id, cx.weak_entity());
    let id = ElementId::Name(format!("party-own-{member}").into());
    let trigger = kit::Value::new(
        (id.clone(), "value"),
        "Change HP",
        super::sheet::numbers_of((now.hp, now.max, now.temp)),
    );
    let layer = MenuButton::value(id, trigger, move |window, cx| {
        let layer = entity.update(cx, |root, cx| {
            let party = &root.app.party;
            let member = party.by_hand.member(member)?;
            let column = kit::v_flex().w(WIDTH).max_w_full().p(S).gap(XS);
            if party.in_fight(member.id) {
                return Some(column.child(fight_line(member.id, false, cx)));
            }
            let now = party.by_hand_hp(&root.pages.party.fight, member);
            Some(column.children(own_rows(member.id, &now, window, cx)))
        });
        let layer = layer.ok().flatten().unwrap_or_else(div);
        layer.into_any_element()
    });
    Some(layer.into_any_element())
}

/// The HP that Splat keeps itself, for the next fight.
fn own_rows(
    member: Uuid,
    now: &CurrentHp,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<gpui::Div> {
    const MOST: i64 = 999;
    let mut first = kit::menu::takes_keyboard(window, cx);
    let hp = (Health::Hp, now.hp.unwrap_or(0), now.max.unwrap_or(MOST));
    let rows = [hp, (Health::Temp, now.temp, MOST)].map(|(value, shown, most)| {
        let id = ElementId::Name(format!("party-own-{member}-{value:?}").into());
        let set = kit::on_edit(cx, move |root: &mut SplatRoot, to: &i64| {
            if *to != shown {
                root.app.party.set_own(member, value, *to);
            }
        });
        let stepper = Stepper::new(id, value.name(), shown, 0..=most)
            .well(stepper::well_for(window, 3))
            .beside()
            .amounts(true)
            .focus_selected(std::mem::take(&mut first))
            .on_enter_or_leave(set)
            .in_layer();
        sync_editor::row(value.name(), LABEL, stepper)
    });
    rows.into_iter()
        .chain([div().child(kit::help(AMOUNTS))])
        .collect()
}

/// Splat has a number of its own, and the sheet can have it now.
fn own_or_sheet(root: &SplatRoot, owner: SheetOwner, cx: &Context<SplatRoot>) -> Option<gpui::Div> {
    let party = &root.app.party;
    let record = party.sheet(&owner.character.to_string())?;
    let member = record.definition.splat_id;
    if !party.splat_only(member) {
        return None;
    }
    let (now, sheet) = (party.sheet_hp(&Default::default(), record), &record.initial);
    let number = |hp: i64, temp: i64| {
        if now.temp == sheet.temporary_hp {
            format!("{hp} HP")
        } else {
            format!("{hp} HP and {temp} temporary HP")
        }
    };
    let mine = number(now.hp?, now.temp);
    let theirs = number(sheet.hp, sheet.temporary_hp);
    if mine == theirs {
        return None;
    }
    let button = |part: &'static str, label| Button::secondary(part, label).density(Density::Read);
    let send = button("party-own-send", "Send Splat’s value")
        .on_click(kit::clicked(cx, move |root| root.app.party.send_own(owner)));
    let drop = button("party-own-sheet", sync_editor::USE_SHEET)
        .on_click(kit::clicked(cx, move |root| {
            root.app.party.drop_own(member)
        }));
    let words = format!("Only Splat has {mine}. The sheet has {theirs}.");
    let block = kit::v_flex().gap(XS).child(kit::help(words));
    Some(block.child(kit::button::line([send, drop])))
}

fn layer(
    root: &SplatRoot,
    owner: SheetOwner,
    value: &SheetValue,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let party = &root.app.party;
    let id = owner.character.to_string();
    let hold = party.hold_of(owner, value);
    let column = kit::v_flex().w(WIDTH).max_w_full().p(S).gap(XS);
    let column = column.children(why(root, owner, value, hold, cx));
    if let Hold::Splat(_) = hold {
        let now = party.sheet(&id).map(|record| {
            let now = party.sheet_hp(&root.pages.party.fight, record);
            (record.definition.splat_id, now)
        });
        let rows = now.map(|(member, now)| own_rows(member, &now, window, cx));
        return column.children(rows.into_iter().flatten());
    }
    let sync = party.combat_for(&id).filter(|sync| sync.ready());
    // The fight has its own numbers. The keyboard gets none of the sheet's here.
    let Some(sync) = sync.filter(|_| hold != Hold::Fight) else {
        return column;
    };
    let (host, name) = (Host::Party(owner), party.reader.member_name(&id));
    let key = sync.place(value).map(|(key, _)| key);
    let ours = |of: &str| match value {
        SheetValue::Life => matches!(of, "hp" | "hp_bonus" | "death"),
        _ => key.as_deref() == Some(of),
    };
    let column = column.child(sync_editor::conflicts_of(host, sync, name, ours, cx));
    let life = *value == SheetValue::Life && hold == Hold::Sheet;
    let column = column.children(life.then(|| own_or_sheet(root, owner, cx)).flatten());
    let mut steps = party.steps(owner, value);
    steps.retain(|step| party.hold(owner, &step.key) == Hold::Sheet);
    if let SheetValue::Conditions = value {
        let editor = sync.editor().filter(|_| hold == Hold::Sheet);
        let boxes = editor.and_then(|now| sync_editor::conditions(host, sync, &now, window, cx));
        return column.children(boxes);
    }
    let mut first = !steps.is_empty() && kit::menu::takes_keyboard(window, cx);
    let mut rows = Vec::new();
    for step in &steps {
        let first = std::mem::take(&mut first);
        let columns = (LABEL, Pixels::ZERO);
        rows.push(sync_editor::step_row_of(
            host, sync, step, columns, first, window, cx,
        ));
    }
    column
        .children(rows)
        .children(life.then(|| kit::help(AMOUNTS)))
}

/// The one step to the values that the fight holds.
fn fight_line(member: Uuid, conditions: bool, cx: &Context<SplatRoot>) -> gpui::Div {
    let open = Link::new("party-value-fight", "Open in the fight").small();
    let open = open.on_click(cx.listener(move |root, _, window, cx| {
        kit::menu::close_open_popup(window, cx);
        let Some(run) = root.app.encounters.run_mut() else {
            return;
        };
        let row = run.rows().iter().position(|p| p.definition.id == member);
        match row {
            Some(row) if conditions => run.conditions_for(row),
            Some(row) => run.inspect_record(row, RowFocus::CurrentHp),
            None => {}
        }
        root.show_page(crate::Page::Run, cx);
    }));
    let line = kit::wrapping_row().gap_x(XS);
    line.child(kit::help(FIGHT_HOLDS)).child(open)
}

/// Who holds the value now, with the one step to it.
fn why(
    root: &SplatRoot,
    owner: SheetOwner,
    value: &SheetValue,
    hold: Hold,
    cx: &Context<SplatRoot>,
) -> Option<gpui::Div> {
    let party = &root.app.party;
    let id = owner.character.to_string();
    let line = kit::wrapping_row().gap_x(XS);
    let line = match hold {
        Hold::Sheet => return None,
        Hold::Fight => {
            let member = party.sheet(&id)?.definition.splat_id;
            fight_line(member, *value == SheetValue::Conditions, cx)
        }
        Hold::Splat(Wait::Offline) | Hold::Nobody(Wait::Offline) => {
            let age = party.sheet(&id).map(record_age)?;
            let connect = super::connect("party-value-connect", cx).small();
            match hold {
                Hold::Splat(_) => {
                    let (own, sync) = if party.combat_sync() {
                        (
                            "Until you connect, only Splat has these numbers.",
                            "Sync resumes when you connect.",
                        )
                    } else {
                        ("Only Splat has these numbers.", "Combat sync is off.")
                    };
                    line.child(kit::help(format!("Read {age}. {own}")))
                        .child(connect)
                        .child(kit::help(sync))
                }
                _ => line
                    .child(kit::help(format!("Read {age}.")))
                    .child(connect)
                    .child(kit::help(CHANGE)),
            }
        }
        Hold::Splat(Wait::SyncOff) | Hold::Nobody(Wait::SyncOff) => {
            let on = Link::new("party-value-sync", SYNC_ON).small();
            let on = on.on_click(kit::clicked(cx, |root| {
                root.app.party.request_combat_sync(true);
            }));
            match hold {
                Hold::Splat(_) => {
                    let own = "Combat sync is off, so only Splat has these numbers.";
                    line.child(kit::help(own)).child(on)
                }
                _ => line.child(on).child(kit::help(CHANGE)),
            }
        }
        Hold::Splat(Wait::Reading) | Hold::Nobody(Wait::Reading) => {
            let error = party.combat_for(&id).and_then(|sync| sync.error.clone());
            line.child(kit::help(error.unwrap_or_else(|| "Reading sheet…".into())))
        }
        Hold::Splat(Wait::Fixed(words)) | Hold::Nobody(Wait::Fixed(words)) => {
            line.child(kit::help(words))
        }
    };
    Some(line)
}

/// The state of the open sheet's sync in a few words. A press opens the rest of it, the conflicts
/// and the rests.
pub(super) fn state(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<MenuButton> {
    let party = &root.app.party;
    let sync = party.combat().filter(|sync| sync.enabled)?;
    let owner = party.selected_owner()?;
    let status = kit::Status::of(&crate::encounter_run::view::sync_status(sync.state()));
    let entity = cx.weak_entity();
    let link = kit::status_link("party-sheet-sync", status).hint("Show Combat sync and the rests");
    Some(MenuButton::details(STATE, link, move |_, cx| {
        let made = entity.update(cx, |root, cx| {
            let party = &root.app.party;
            let sync = party.combat()?;
            let name = party.reader.member_name(party.selected_sheet()?);
            let host = Host::Party(owner);
            let editor = sync.editor();
            let limits = editor.map_or_else(Vec::new, |now| sync_editor::limits(sync, &now));
            let column = kit::v_flex().w(WIDTH).max_w_full().p(S).gap(S);
            let column = column
                .child(kit::status(&sync_editor::state(sync)))
                .children(limits)
                .child(sync_editor::conflicts(host, sync, name, cx))
                .child(sync_editor::recovery(host, sync, cx));
            Some(column.into_any_element())
        });
        let made = made.ok().flatten();
        made.unwrap_or_else(|| div().into_any_element())
    }))
}

/// Opens [`state`] for the DM who comes to settle it.
pub(super) fn open_state(root: &mut SplatRoot, window: &mut Window, cx: &mut gpui::App) {
    if std::mem::take(&mut root.pages.party.open_state)
        && root.app.party.combat().is_some_and(|sync| sync.enabled)
    {
        kit::menu::open_popup(STATE, window, cx);
    }
}
