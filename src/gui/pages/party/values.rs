//! The values of a linked sheet that the DM changes where they stand. A press opens the numbers,
//! or says who holds them now ([`Party::hold`]).
//!
//! [`Party::hold`]: splat_party::party::Party::hold
use super::sync_editor::{self, Host, LABEL};
use crate::encounter_run::RowFocus;
use crate::gui::SplatRoot;
use crate::gui::kit::{self, Link, MenuButton};
use crate::gui::theme::{S, XS};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    WeakEntity, Window, div, px,
};
use splat_party::combat_sync::editor::{Field, SheetValue};
use splat_party::party::{Hold, SheetOwner, Wait, record_age};

const WIDTH: Pixels = px(440.);
const STATE: &str = "party-sheet-state";
const FIGHT_HOLDS: &str = "The open fight holds these values.";

#[derive(Clone)]
pub(super) struct Values {
    root: WeakEntity<SplatRoot>,
    owner: SheetOwner,
    /// A press on Inspiration changes it at once.
    inspired: Option<bool>,
}

impl Values {
    /// The values of the open sheet.
    pub fn new(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<Self> {
        let party = &root.app.party;
        let owner = party.selected_owner()?;
        let ours = party.hold_of(owner, &SheetValue::Inspiration) == Hold::Sheet;
        let inspired = ours
            .then(|| party.combat()?.value(&Field::Inspiration))
            .flatten();
        Some(Self {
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
        let this = self.clone();
        if let (SheetValue::Inspiration, Some(on)) = (&value, self.inspired) {
            let trigger = trigger.on_click(move |_, _, cx| {
                let _ = this.root.update(cx, |root, cx| {
                    let party = &mut root.app.party;
                    party.set_value(this.owner, &Field::Inspiration, (!on).into());
                    party.end_edit();
                    cx.notify();
                });
            });
            return trigger.into_any_element();
        }
        MenuButton::value(id, trigger, move |window, cx| {
            let layer = this.root.update(cx, |root, cx| {
                layer(root, this.owner, &value, window, cx).into_any_element()
            });
            layer.unwrap_or_else(|_| div().into_any_element())
        })
        .into_any_element()
    }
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
    column.children(rows)
}

/// Who holds the value now, with the one step to it.
fn why(
    root: &SplatRoot,
    owner: SheetOwner,
    value: &SheetValue,
    hold: Hold,
    cx: &Context<SplatRoot>,
) -> Option<gpui::Div> {
    const CHANGE: &str = "to change these values.";
    let party = &root.app.party;
    let id = owner.character.to_string();
    let line = kit::wrapping_row().gap_x(XS);
    let line = match hold {
        Hold::Sheet => return None,
        Hold::Fight => {
            let member = party.sheet(&id)?.definition.splat_id;
            let conditions = *value == SheetValue::Conditions;
            let open = Link::new("party-value-fight", "Open in the fight").small();
            let open = open.on_click(cx.listener(move |root, _, window, cx| {
                kit::menu::close_open_popup(window, cx);
                let Some(run) = root.app.encounters.run_mut() else {
                    return;
                };
                let row = run.rows().iter().position(|p| p.definition.id == member);
                match row {
                    Some(row) if conditions => run.conditions_for(row),
                    Some(row) => run.inspect_record(row, RowFocus::CorrectTotal),
                    None => {}
                }
                root.show_page(crate::Page::Run, cx);
            }));
            line.child(kit::help(FIGHT_HOLDS)).child(open)
        }
        Hold::Nobody(Wait::Offline) => {
            let age = party.sheet(&id).map(record_age)?;
            line.child(kit::help(format!("Read {age}.")))
                .child(super::connect("party-value-connect", cx).small())
                .child(kit::help(CHANGE))
        }
        Hold::Nobody(Wait::SyncOff) => {
            let on = Link::new("party-value-sync", "Turn on Combat sync").small();
            let on = on.on_click(kit::clicked(cx, |root| {
                root.app.party.request_combat_sync(true);
            }));
            line.child(on).child(kit::help(CHANGE))
        }
        Hold::Nobody(Wait::Reading) => {
            let error = party.combat_for(&id).and_then(|sync| sync.error.clone());
            line.child(kit::help(error.unwrap_or_else(|| "Reading sheet…".into())))
        }
        Hold::Nobody(Wait::Fixed(words)) => line.child(kit::help(words)),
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
