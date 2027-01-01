//! `Add to encounter…`: the one question of every page that shows a creature.

use super::*;
use crate::design::{PendingCount, ResultOrder};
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum From {
    Library,
    World,
    Lookup,
}

#[derive(Default)]
pub(crate) struct State {
    form: Option<Form>,
    /// At most one unfinished count per reader. Selecting another creature ends it.
    numbers: HashMap<From, (Uuid, PendingCount)>,
    /// The newest result, for the page that asked. It ends when the DM leaves that page.
    added: Option<(ResultOrder, From, crate::Page)>,
}

struct Form {
    creature: Uuid,
    name: String,
    count: PendingCount,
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

/// A different encounter may still accept a creature that this draft cannot take.
pub(crate) fn direct_blocked(root: &SplatRoot, from: From, id: Uuid) -> Option<String> {
    blocked(root, from, id).or_else(|| root.app.encounters.cannot_add_from_library(id))
}

/// What needs fixing before the DM can choose any encounter.
pub(crate) fn blocked(root: &SplatRoot, from: From, creature: Uuid) -> Option<String> {
    let files = root.app.lookup.index().and_then(|index| {
        let at = index.position(creature)?;
        newcomer(root, &index, at)?.refused(&index)
    });
    files
        .or_else(|| root.app.encounters.cannot_join(creature))
        .or_else(|| miscounted(root, from, creature))
}

/// One destination for the reader, row commands and drops, including the selected group.
pub(crate) fn words(root: &SplatRoot, creature: &str) -> (String, String) {
    let page = &root.app.encounters;
    let Some((key, name)) = page.library_destination() else {
        return (LABEL.into(), format!("Add {creature} to an encounter…"));
    };
    let full = format!("Add {creature} to {name}");
    let suffix = page.open.title().is_some_and(|(open, plain)| {
        key == open && name != splat_encounters_ui::encounters::shown_name(&plain)
    });
    let name = if suffix {
        crate::matching::cut_from(&name, name.len(), NAME_WIDTH, NAME_WIDTH)
    } else {
        crate::matching::cut_around(&name, 0, NAME_WIDTH)
    };
    (format!("Add to {name}"), full)
}

/// A drop uses the count of this Lookup result only. Recheck the exact file at release.
pub(crate) fn drop_entry(root: &mut SplatRoot, roster: Roster, file: &kit::drag::Entry) {
    let amount = count(root, From::Lookup, file.id);
    let page = &mut root.app.encounters;
    let add = page
        .drop_adds(roster, file)
        .and_then(|id| page.add_from_reader(id, amount?));
    if let Err(why) = add {
        page.open.row_acts.refuse(why);
    }
}

/// With an editor beside the reader, use the same row action as a drop. An open group is
/// still the destination when the DM has moved to another page.
pub(crate) fn press(root: &mut SplatRoot, creature: Uuid, from: From, cx: &mut Context<SplatRoot>) {
    let Ok(count) = count(root, from, creature) else {
        return;
    };
    let page = &mut root.app.encounters;
    let Some((key, _)) = page.library_destination() else {
        return ask(root, creature, from, cx);
    };
    let beside = root.app.page == crate::Page::Encounters;
    let roster = page.open.draft.as_ref().filter(|draft| draft.key == key);
    let result = if let Some(draft) = roster.filter(|_| !beside) {
        let id = draft.id;
        page.add_to_encounter(Some(id), creature, count)
            .map(|result| {
                added(root, id, result, from);
            })
    } else {
        page.add_from_reader(creature, count).map(|result| {
            if !beside {
                page.open.row_acts.offer("Open draft", |page| {
                    page.resume_open();
                    page.asks.push(crate::requests::Ask::Encounters);
                });
                root.pages.encounters.add_to.added = Some((result, from, root.app.page));
            }
        })
    };
    if let Err(why) = result {
        ask(root, creature, from, cx);
        if let Some(form) = &mut root.pages.encounters.add_to.form {
            form.error = Some(why);
        }
    }
    cx.notify();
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
    let count = number(root, from, creature);
    if count.current().is_none() {
        return;
    }
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    let Some(at) = index
        .position(creature)
        .filter(|&at| offered(root, &index, at))
    else {
        return;
    };
    let places = list::with_story(root, |page, story| page.add_places(story));
    root.pages.encounters.add_to.form = Some(Form {
        creature,
        name: index.items[at].name_with_file(),
        count,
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
    let open = |from| match from {
        From::Library => page == crate::Page::Library,
        From::World => page == crate::Page::World,
        // Arrange shows a preview of the same reader.
        From::Lookup => root.app.lookup.place() != crate::lookup::Place::Closed,
    };
    state.added = state
        .added
        .filter(|(_, from, on)| *on == page && open(*from));
    state.numbers.retain(|from, (id, _)| {
        let current = match from {
            From::Library => root.app.library.open_id(),
            From::Lookup => root.app.lookup.current_id(),
            From::World => root.app.world_page.reader.showing(),
        };
        open(*from) && current == Some(*id) && !root.app.encounters.has_run()
    });
}

/// Trackers can cover Lookup without ending its visit.
fn reader_add(root: &SplatRoot) -> Option<(ResultOrder, From)> {
    let (id, from, page) = root.pages.encounters.add_to.added?;
    let covered = from == From::Lookup && root.app.lookup.on_trackers();
    (page == root.app.page && !covered).then_some((id, from))
}

/// A reader can keep a result for Recent actions after its message closes.
pub(crate) fn reader_owns(root: &SplatRoot, id: ResultOrder) -> bool {
    reader_add(root).is_some_and(|(owned, _)| owned == id)
}

/// The result of the last add from this part of the window.
pub(crate) fn results(root: &SplatRoot, from: From, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    let id = match from {
        From::Library => "library-encounter-add",
        From::World => "world-encounter-add",
        From::Lookup => "lookup-encounter-add",
    };
    let Some((shown, _)) = reader_add(root).filter(|(_, asked)| *asked == from) else {
        return Vec::new();
    };
    let page = &root.app.encounters;
    if let Some(row) = page.row_results().find(|act| act.id == shown) {
        return kit::acts(
            id,
            [row],
            cx,
            |root| &mut root.app.encounters,
            |page| &mut page.open.row_acts,
        );
    }
    let acts = page.acts.newest_first().filter(|act| act.id == shown);
    kit::acts(
        id,
        acts,
        cx,
        |root: &mut SplatRoot| &mut root.app.encounters,
        |page| &mut page.acts,
    )
}

const WRONG: &str = "Correct the creature count first.";

fn number(root: &SplatRoot, from: From, creature: Uuid) -> PendingCount {
    root.pages
        .encounters
        .add_to
        .numbers
        .get(&from)
        .filter(|(id, _)| *id == creature)
        .map(|(_, n)| n.clone())
        .unwrap_or_default()
}

pub(crate) fn count(root: &SplatRoot, from: From, creature: Uuid) -> Result<u64, &'static str> {
    number(root, from, creature)
        .current()
        .map(i64::unsigned_abs)
        .ok_or(WRONG)
}

pub(crate) fn miscounted(root: &SplatRoot, from: From, creature: Uuid) -> Option<String> {
    count(root, from, creature).err().map(str::to_owned)
}

pub(crate) fn copies(root: &SplatRoot, from: From, id: Uuid) -> String {
    count(root, from, id)
        .map(crate::encounters::times)
        .unwrap_or_default()
}

/// Menu items stand away from the count field.
pub(crate) fn menu_label(root: &SplatRoot, from: From, id: Uuid, label: &str) -> SharedString {
    match count(root, from, id) {
        Ok(n) if n > 1 => format!("{label} · {n} creatures").into(),
        _ => label.to_owned().into(),
    }
}

fn range() -> std::ops::RangeInclusive<i64> {
    1..=i64::try_from(MAX_COUNT).expect("the largest encounter count fits a stepper")
}

fn count_well(window: &Window) -> Pixels {
    kit::stepper::well_for(window, kit::stepper::digits(*range().end()))
}

pub(crate) fn counter(
    root: &SplatRoot,
    from: From,
    creature: Uuid,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> Option<kit::Stepper> {
    if root.app.encounters.has_run() || !root.app.encounters.joins_many(creature) {
        return None;
    }
    let n = number(root, from, creature);
    let update = kit::on_edit(
        cx,
        move |root: &mut SplatRoot, next: &Result<i64, String>| {
            let mut count = number(root, from, creature);
            count.review(next);
            root.pages
                .encounters
                .add_to
                .numbers
                .insert(from, (creature, count));
        },
    );
    let id = name_id(format!("start-count-{from:?}-{creature}"));
    let (accepted, rejected) = n.field();
    let stepper = kit::Stepper::new(id, "How many to fight", accepted, range())
        .well(count_well(window))
        .review(rejected, update);
    Some(stepper)
}

pub(crate) fn counter_width(window: &Window) -> Pixels {
    count_well(window) + kit::stepper::well_offset() * 2.0
}

/// A count travels with its action when the line wraps.
pub(crate) fn counted(button: AnyElement, counter: Option<kit::Stepper>) -> AnyElement {
    let Some(counter) = counter else {
        return button;
    };
    kit::h_flex()
        .flex_none()
        .gap(XS)
        .child(button)
        .child(counter)
        .into_any_element()
}

fn add(root: &mut SplatRoot, to: Option<Uuid>) {
    let state = &mut root.pages.encounters.add_to;
    let Some(form) = &mut state.form else { return };
    let Some(count) = form.count.current() else {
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
                form.count.review(n);
                form.error = None;
            }
        });
        let (n, rejected) = form.count.field();
        let stepper = kit::Stepper::new("add-to-count", "How many", n, range())
            .well(count_well(window))
            .review(rejected, set);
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
