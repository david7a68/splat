//! `Add to encounter…`: the one question of every page that shows a creature.

use super::*;
use crate::design::ResultOrder;
use crate::gui::theme::{Density, FORM_WIDTH, ICON_SLOT};
use crate::lookup::ContentIndex;
use crate::world::StartFight;
use gpui::FocusHandle;
use splat::content::encounter_group::MAX_COUNT;
use splat_encounters_ui::encounters::AddPlace;

pub(crate) const LABEL: &str = "Add to encounter…";
/// The letters of the name of an encounter on a button.
const NAME_WIDTH: usize = 28;

/// The part of the window that asked. The result shows at its foot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum From {
    Library,
    World,
    Lookup,
}

#[derive(Default)]
pub(crate) struct State {
    form: Option<Form>,
    number: Option<(From, Uuid, Result<i64, String>)>,
    /// The newest result, for the page that asked. It ends when the DM leaves that page.
    added: Option<(ResultOrder, From, crate::Page)>,
}

struct Form {
    creature: Uuid,
    name: String,
    count: Result<i64, String>,
    /// An NPC joins once.
    many: bool,
    places: Vec<AddPlace>,
    /// The first choice, which has the keyboard at the start.
    first: FocusHandle,
    from: From,
    error: Option<String>,
}

/// The creature at `at` as an encounter and a fight take it. `None`: no encounter can hold it.
fn newcomer(root: &SplatRoot, index: &ContentIndex, at: usize) -> Option<StartFight> {
    root.app.campaigns.active_id()?;
    let fight = crate::world::start_fight(index.items.get(at)?, index)?;
    fight.creature.is_some().then_some(fight)
}

pub(crate) fn offered(root: &SplatRoot, index: &ContentIndex, at: usize) -> bool {
    newcomer(root, index, at).is_some()
}

/// Why it waits: two files have its id, or no encounter can take it.
pub(crate) fn blocked(root: &SplatRoot, creature: Uuid) -> Option<String> {
    let files = root.app.lookup.index().and_then(|index| {
        let at = index.position(creature)?;
        newcomer(root, &index, at)?.refused(&index)
    });
    files.or_else(|| root.app.encounters.cannot_join(creature))
}

/// `Add to <name>`: the open encounter takes the creature with one press.
pub(crate) fn open_label(root: &SplatRoot) -> Option<String> {
    let page = &root.app.encounters;
    let (id, name) = page.open_place()?;
    let plain = splat_encounters_ui::encounters::shown_name(page.encounter_name(id)?);
    let name = if name == plain {
        crate::matching::cut_around(&name, 0, NAME_WIDTH)
    } else {
        crate::matching::cut_from(&name, name.len(), NAME_WIDTH, NAME_WIDTH)
    };
    Some(format!("Add to {name}"))
}

/// The act of a reader: its words, and its name with the creature in it.
pub(crate) fn words(root: &SplatRoot, creature: &str) -> (String, String) {
    match root.app.encounters.open_place().zip(open_label(root)) {
        Some(((_, name), label)) => (label, format!("Add {creature} to {name}")),
        None => (LABEL.into(), format!("Add {creature} to an encounter…")),
    }
}

/// Add to the open encounter. With none open, ask.
pub(crate) fn press(root: &mut SplatRoot, creature: Uuid, from: From, cx: &mut Context<SplatRoot>) {
    let open = root.app.encounters.open_place();
    let count = count(root, from, creature);
    let (Some((to, _)), Ok(count)) = (open, count) else {
        return ask(root, creature, from, cx);
    };
    let page = &mut root.app.encounters;
    match page.add_to_encounter(Some(to), creature, count) {
        Ok(result) => {
            added(root, to, result, from);
            cx.notify();
        }
        // The question says why, and has the other encounters.
        Err(why) => {
            ask(root, creature, from, cx);
            if let Some(form) = &mut root.pages.encounters.add_to.form {
                form.error = Some(why);
            }
        }
    }
}

/// Keep the result beside the creature. It leads to the encounter, unless that is on screen too.
fn added(root: &mut SplatRoot, to: Uuid, result: ResultOrder, from: From) {
    let page = root.app.page;
    let encounters = &mut root.app.encounters;
    if page != crate::Page::Encounters || encounters.open_encounter() != Some(to) {
        encounters.offer_visit(to);
    }
    root.pages.encounters.add_to.added = Some((result, from, page));
}

/// Ask where the creature goes. `creature` is the entry on screen: a creature or an NPC note.
pub(crate) fn ask(root: &mut SplatRoot, creature: Uuid, from: From, cx: &mut Context<SplatRoot>) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    let at = index.position(creature);
    let Some(fight) = at.and_then(|at| newcomer(root, &index, at)) else {
        return;
    };
    let places = list::with_story(root, |page, story| page.add_places(story));
    root.pages.encounters.add_to.form = Some(Form {
        creature,
        name: fight.name,
        count: number(root, from, creature),
        many: root.app.encounters.joins_many(creature),
        places,
        first: cx.focus_handle().tab_stop(true),
        from,
        error: None,
    });
    cx.notify();
}

pub(super) fn poll(root: &mut SplatRoot) {
    let page = root.app.page;
    let state = &mut root.pages.encounters.add_to;
    let visible = |from| match from {
        From::Library => page == crate::Page::Library,
        From::World => page == crate::Page::World,
        From::Lookup => root.app.lookup.open || page == crate::Page::Screen,
    };
    state.added = state
        .added
        .filter(|(_, from, on)| *on == page && visible(*from));
    if let Some((from, id, _)) = &state.number {
        let current = match from {
            From::Library => root
                .app
                .library
                .open_note()
                .and_then(|note| note.entry.as_ref())
                .map(|entry| entry.id),
            From::Lookup => root.app.lookup.current_id(),
            From::World => root.app.world_page.reader.showing(),
        };
        if !visible(*from) || current != Some(*id) || root.app.encounters.has_run() {
            state.number = None;
        }
    }
}

/// Whether the result `id` is on screen beside the creature.
pub(crate) fn shows(root: &SplatRoot, id: ResultOrder) -> bool {
    let added = root.pages.encounters.add_to.added;
    added.is_some_and(|(shown, _, page)| shown == id && page == root.app.page)
}

/// The result of the last add from this part of the window.
pub(crate) fn results(root: &SplatRoot, from: From, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    let id = match from {
        From::Library => "library-encounter-add",
        From::World => "world-encounter-add",
        From::Lookup => "lookup-encounter-add",
    };
    let added = root.pages.encounters.add_to.added;
    let own = added.filter(|(_, asked, _)| *asked == from);
    let acts = root.app.encounters.acts.newest_first();
    let acts = acts.filter(|act| own.is_some_and(|(shown, ..)| shown == act.id));
    kit::acts(
        id,
        acts,
        cx,
        |root: &mut SplatRoot| &mut root.app.encounters,
        |page| &mut page.acts,
    )
}

const WRONG: &str = "Correct the creature count first.";

fn number(root: &SplatRoot, from: From, creature: Uuid) -> Result<i64, String> {
    let value = &root.pages.encounters.add_to.number;
    value
        .as_ref()
        .filter(|(who, id, _)| (*who, *id) == (from, creature))
        .map_or(Ok(1), |(_, _, n)| n.clone())
}

pub(crate) fn count(root: &SplatRoot, from: From, creature: Uuid) -> Result<u64, &'static str> {
    number(root, from, creature)
        .map(i64::unsigned_abs)
        .map_err(|_| WRONG)
}

fn range() -> std::ops::RangeInclusive<i64> {
    1..=i64::try_from(MAX_COUNT).expect("the largest encounter count fits a stepper")
}

pub(crate) fn counted(
    root: &SplatRoot,
    from: From,
    creature: Uuid,
    button: AnyElement,
    cx: &Context<SplatRoot>,
) -> (AnyElement, Pixels) {
    if root.app.encounters.has_run() || !root.app.encounters.joins_many(creature) {
        return (button, gpui::px(0.));
    }
    let n = number(root, from, creature);
    let update = kit::on_edit(
        cx,
        move |root: &mut SplatRoot, next: &Result<i64, String>| {
            root.pages.encounters.add_to.number = Some((from, creature, next.clone()));
        },
    );
    let id = name_id(format!("start-count-{from:?}-{creature}"));
    let stepper = kit::Stepper::new(id, "How many to fight", *n.as_ref().unwrap_or(&1), range())
        .review(n.as_ref().err().map(String::as_str), update);
    let width = kit::stepper::MIN_WELL + kit::stepper::well_offset() * 2.0 + XS;
    let pair = kit::h_flex()
        .flex_none()
        .gap(XS)
        .child(button)
        .child(stepper);
    (pair.into_any_element(), width)
}

fn add(root: &mut SplatRoot, to: Option<Uuid>) {
    let state = &mut root.pages.encounters.add_to;
    let Some(form) = &mut state.form else { return };
    let Ok(count) = &form.count else {
        form.error = Some(WRONG.into());
        return;
    };
    match root
        .app
        .encounters
        .add_to_encounter(to, form.creature, count.unsigned_abs())
    {
        Ok(result) => {
            let from = form.from;
            (state.form, state.added) = (None, None);
            if let Some(to) = to {
                added(root, to, result, from);
            }
        }
        Err(why) => form.error = Some(why),
    }
}

fn close(root: &mut SplatRoot) {
    root.pages.encounters.add_to.form = None;
}

pub(crate) fn dialog(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let form = root.pages.encounters.add_to.form.as_ref()?;
    let name = &form.name;
    let count = form.many.then(|| {
        let set = kit::on_edit(cx, |root: &mut SplatRoot, n: &Result<i64, String>| {
            if let Some(form) = &mut root.pages.encounters.add_to.form {
                form.count = n.clone();
                form.error = None;
            }
        });
        let n = *form.count.as_ref().unwrap_or(&1);
        let stepper = kit::Stepper::new("add-to-count", "How many", n, range())
            .review(form.count.as_ref().err().map(String::as_str), set);
        kit::field("How many", None, None, stepper)
    });
    let mut places = kit::v_flex();
    for (at, place) in form.places.iter().enumerate() {
        let to = place.id;
        let button = kit::Button::quiet(("add-to-place", at), place.name.clone())
            .icon(icons::ADD)
            .name(format!("Add to {}", place.name))
            .density(Density::Read)
            .full_width()
            .on_click(kit::clicked(cx, move |root| add(root, Some(to))));
        let button = if place.detail.is_empty() {
            button
        } else {
            button.suffix(Some(place.detail.clone()))
        };
        places = places.child(match at {
            0 => button.focus_handle(&form.first),
            _ => button,
        });
        if let Some(summary) = &place.summary {
            places = places.child(
                kit::text::one_line(Type::Small, colors().muted, summary.clone()).pl(S + ICON_SLOT),
            );
        }
    }
    let all = editor::GroupOwners { unsaved: true };
    let other = kit::Picker::new("add-to-other", "Another encounter", all, cx)
        .choices_width(FORM_WIDTH)
        .placeholder("Find another encounter")
        .search_name("Find an encounter")
        .density(Density::Read)
        .on_pick(|root: &mut SplatRoot, pick, _, cx| {
            if let kit::Pick::Row(to) = pick {
                add(root, Some(to));
                cx.notify();
            }
            kit::Answer::Took
        });
    let any = !form.places.is_empty();
    let error = form.error.clone();
    let error = error.map(|why| kit::Message::new(kit::Tone::Error, why).small());
    let cancel = kit::Button::secondary("add-to-cancel", "Cancel");
    let new = kit::Button::secondary("add-to-new", "New encounter")
        .name(format!("New encounter with {name}"))
        .icon(icons::ADD)
        .on_click(kit::clicked(cx, |root| add(root, None)));
    let new = if any {
        new
    } else {
        new.focus_handle(&form.first)
    };
    let dialog = kit::Dialog::new("add-to-encounter", format!("Add “{name}” to an encounter"))
        .initial_focus(form.first.clone())
        .children(count)
        .children(any.then_some(places))
        .children(any.then(|| kit::field("Another encounter", None, None, other)))
        .children(error)
        .action(cancel.on_click(kit::clicked(cx, close)))
        .action(new);
    let dialog = dialog.on_escape(kit::on_act(cx, close));
    Some(dialog.present(window, cx))
}
