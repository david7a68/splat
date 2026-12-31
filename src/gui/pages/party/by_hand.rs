//! The form of a party member made by hand.
use crate::gui::theme::{self, Density, L, M, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div, px,
};
use splat_content::combat::{CONDITIONS, exhaustion};
use splat_content::content::overrides::one_condition;
use splat_party::members::{Draft, Field, Form, OnDisk};

pub(super) fn add(root: &mut SplatRoot) {
    super::uncover(root);
    let hand = &mut root.app.party.by_hand;
    hand.add();
    root.pages.party.focus_name = hand.form.as_ref().is_some_and(|draft| draft.id().is_none());
}

pub(crate) fn save_key(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    if !root.pages.party.reviewing {
        root.app.party.by_hand.save();
        cx.notify();
    }
}

fn named(part: &str, key: &str) -> ElementId {
    ElementId::Name(format!("party-hand-{part}:{key}").into())
}

/// Three columns of boxes. With less room beside the fields, the conditions stand below them.
const CONDITIONS_WIDTH: Pixels = px(420.);

pub(super) fn pane(
    root: &mut SplatRoot,
    room: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let draft = root.app.party.by_hand.form.clone()?;
    let save = root.app.party.by_hand.bar_state()?;
    let new = draft.of.is_none();
    let place = match root.app.party.by_hand.opened_new() {
        true => "new".to_owned(),
        false => draft.key(),
    };
    let focus_name = std::mem::take(&mut root.pages.party.focus_name);
    let bar = kit::SaveBar::new("party-hand", "Save character", &save)
        .key(root.pages.save.on_page())
        .steady(true)
        .on_save(kit::clicked(cx, |root| root.app.party.by_hand.save()))
        .on_discard(kit::clicked(cx, |root| root.app.party.by_hand.discard()));
    let bar = if new {
        bar.on_cancel(kit::clicked(cx, |root| root.app.party.by_hand.cancel()))
    } else {
        bar
    };
    let mut disk = None;
    let (words, keep, load) = match root.app.party.by_hand.on_disk(&draft) {
        OnDisk::Same => ("", false, ""),
        OnDisk::Changed(now) => {
            disk = Some(now);
            let words = "The note changed. Keep your edits on the new note, or load the file. After loading, Undo restores your edits.";
            (words, true, "Load the file")
        }
        OnDisk::Gone => {
            let words = "The note is gone. Keep your edits to save the character again.";
            (words, true, "Discard my edits")
        }
        OnDisk::Unreadable(why) => (why, false, "Discard my edits"),
    };
    let conflict = save.conflict.then(|| {
        let message = kit::Message::new(kit::Tone::Warning, words.to_owned()).actions_under();
        let keep = keep.then(|| {
            kit::Button::secondary("party-hand-keep", "Keep my edits")
                .on_click(kit::clicked(cx, |root| root.app.party.by_hand.keep_edits()))
        });
        let load = kit::Button::secondary("party-hand-load", load)
            .on_click(kit::clicked(cx, |root| root.app.party.by_hand.discard()));
        keep.into_iter()
            .chain([load])
            .fold(message, kit::Message::action)
    });
    let error = draft
        .error
        .clone()
        .map(|error| kit::Message::new(kit::Tone::Error, error));
    let fields = fields(&draft, &place, disk, focus_name, cx);
    let conditions = conditions(&draft, &place, disk, window, cx);
    let beside = room >= theme::READER_MEASURE + L + CONDITIONS_WIDTH;
    let fields = if beside {
        let fields = fields.w(theme::READER_MEASURE).flex_none();
        let conditions = conditions.flex_1().min_w_0();
        let row = kit::flex_row().items_start().gap(L);
        row.child(fields).child(conditions)
    } else {
        fields.child(conditions.pt(L))
    };
    let fields = kit::pane_step::reader(fields);
    // The conditions have the width of the fields at most.
    let width = match beside {
        true => theme::READER_MEASURE * 2. + L,
        false => theme::READER_MEASURE,
    };
    let column = kit::v_flex()
        .gap(XS)
        .child(kit::target(
            heading(root, &draft, super::narrow(room), cx),
            "party-hand-heading",
        ))
        .child(bar);
    let column = kit::PaneStop::new(named("form", &place))
        .surface(column)
        .children(error)
        .children(conflict)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(kit::scroll_column(named("scroll", &place), fields)),
        )
        .size_full()
        .max_w(width);
    if new {
        let leave = kit::on_act(cx, |root| root.app.party.by_hand.cancel());
        let form = kit::pane_step::page_form(Default::default(), leave);
        return Some(form.size_full().child(column).into_any_element());
    }
    let form = kit::pane_step::saved_page_form();
    Some(form.size_full().child(column).into_any_element())
}

fn heading(root: &SplatRoot, draft: &Draft, alone: bool, cx: &Context<SplatRoot>) -> gpui::Div {
    let c = colors();
    let party = &root.app.party;
    let size = px(splat_party::party::SHEET_PORTRAIT);
    let member = draft.id().and_then(|id| party.by_hand.member(id));
    let title = draft.title();
    let picture = kit::portrait(member.and_then(|m| m.portrait.as_deref()), title, size);
    let hp = member.and_then(|member| super::values::of_hand(root, member, cx));
    let source = member.filter(|_| alone).and_then(|member| {
        let (at, _) = party.member_of(member.id)?;
        super::glances(root).get(at)?.source_label(true)
    });
    // The form has the conditions of the note.
    let fight = draft.id().and_then(|id| root.pages.party.fight.get(&id));
    let changes = fight.zip(member).and_then(|(row, member)| {
        let facts = &member.facts;
        let ac = (row.armor_class != facts.armor_class)
            .then(|| format!("AC {}", splat_party::party_bar::known(row.armor_class)));
        let bonus = (row.initiative_bonus != facts.initiative).then(|| {
            let bonus = row
                .initiative_bonus
                .map_or_else(|| "—".into(), crate::design::signed);
            format!("Initiative {bonus}")
        });
        let changes: Vec<_> = ac.into_iter().chain(bonus).collect();
        (!changes.is_empty())
            .then(|| kit::secondary_text(format!("In this fight: {}", changes.join(" · "))))
    });
    let fight = fight.map(|row| row.conditions.as_slice());
    let conditions = super::condition_lines(fight, "", Vec::new());
    let words = kit::v_flex()
        .flex_1()
        .min_w_0()
        .child(kit::text::one_line(Type::Title, c.text, title.to_owned()))
        .child(
            kit::h_flex()
                .gap(M)
                .children(hp)
                .child(kit::secondary_text("Made by hand"))
                .children(member.map(|m| super::notes(root, m.id, &m.facts.name, cx))),
        )
        .children(source.map(|words| kit::text::one_line(Type::Small, c.muted, words)))
        .children(changes)
        .children(conditions.into_iter().map(kit::secondary_text));
    let delete = draft.id().map(|id| {
        kit::Button::quiet("party-hand-delete", "Delete character")
            .name(format!("Delete {}", draft.saved.name))
            .blocked(party.by_hand.delete_blocker(id))
            .on_click(kit::clicked(cx, move |root| {
                root.app.party.by_hand.delete(id)
            }))
    });
    kit::h_flex()
        .gap(M)
        .min_h(Density::Read.control())
        .child(picture)
        .child(words)
        .children(delete)
}

/// The boxes of a linked character, then the names that only the note has.
fn conditions(
    draft: &Draft,
    place: &str,
    disk: Option<&Form>,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let (held, saved) = (&draft.form.conditions, &draft.saved.conditions);
    let known = || CONDITIONS.iter().map(|(_, name)| *name);
    let mut names: Vec<_> = known().map(str::to_owned).collect();
    for name in saved.iter().chain(held) {
        if !names.iter().any(|known| one_condition(name, known)) {
            names.push(name.clone());
        }
    }
    let level = held.iter().find_map(|held| exhaustion(held));
    let boxes = names.into_iter().map(|name| {
        let is = |held: &&String| one_condition(held, &name);
        let on = held.iter().any(|held| is(&held));
        // Off and on again gives the words of the note, with the level of Exhaustion.
        let words = saved.iter().find(is).unwrap_or(&name).clone();
        let shown = splat_content::combat::condition_label(&name, level);
        kit::Checkbox::new(named(&format!("condition-{name}"), place), shown, on).on_click(
            kit::clicked(cx, move |root| {
                root.app.party.by_hand.set_condition(&words, !on)
            }),
        )
    });
    let boxes = super::sync_editor::condition_boxes(boxes.collect(), window);
    let level = level.map(|level| {
        let label = "Exhaustion level";
        let saved = saved.clone();
        let level = kit::Stepper::new(named("exhaustion", place), label, level.into(), 1..=6)
            .beside()
            .on_enter_or_leave(kit::on_edit(cx, move |root, to: &i64| {
                if *to != i64::from(level) {
                    // The level of the note comes back in the words of the note.
                    let mut saved = saved.iter();
                    let same = saved.find(|held| exhaustion(held).map(i64::from) == Some(*to));
                    let name = same.cloned();
                    let name = name.unwrap_or_else(|| format!("Exhaustion ({to})"));
                    root.app.party.by_hand.set_condition(&name, true);
                }
            }));
        super::sync_editor::row(label, super::sync_editor::LABEL, level)
    });
    let on_disk = disk.map(|disk| &disk.conditions);
    let on_disk = on_disk.filter(|disk| *disk != held || *disk != saved);
    let on_disk = on_disk.map(|disk| match disk.is_empty() {
        true => "On disk: no conditions".to_owned(),
        false => format!("On disk: {}", disk.join(", ")),
    });
    let open = !saved.is_empty() || !held.is_empty();
    let section = kit::Section::new(named("conditions", place), "Conditions", open);
    // A closed section does not hide what is on disk.
    kit::v_flex()
        .gap(XS)
        .child(section.child(kit::v_flex().gap(XS).child(boxes).children(level)))
        .children(on_disk.map(kit::secondary_text))
}

fn fields(
    draft: &Draft,
    place: &str,
    disk: Option<&Form>,
    focus_name: bool,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let text = |field: Field, width: Option<Pixels>| {
        let mine = draft.form.value(field);
        let id = named(field.label(), place);
        let mut input = kit::TextField::new(id, mine.clone())
            .name(field.label())
            .focus_selected(focus_name && field == Field::Name)
            .disabled(draft.locked.is_some() && matches!(field, Field::Level | Field::Class))
            .on_change(kit::on_edit(cx, move |root, words: &str| {
                root.app.party.by_hand.edit(field, words);
            }))
            .on_enter(kit::on_act(cx, |root| root.app.party.by_hand.save()));
        if let Some(width) = width {
            input = input.width(width).number();
        }
        let disk = disk.map(|disk| disk.value(field));
        let disk = disk.filter(|disk| *disk != mine || *disk != draft.saved.value(field));
        let on_disk = |disk: String| {
            let words = if disk.is_empty() { "empty" } else { &disk };
            kit::secondary_text(format!("On disk: {words}"))
        };
        kit::field(field.label(), None, None, input).children(disk.map(on_disk))
    };
    let number = |field| text(field, Some(px(72.0))).flex_1().min_w_0();
    let line = |numbers: [Field; 3]| {
        kit::flex_row()
            .gap(M)
            .items_start()
            .children(numbers.map(number))
    };
    let guest = draft.form.guest;
    let on_disk = disk.map(|disk| disk.guest);
    let on_disk = on_disk.filter(|disk| *disk != guest || *disk != draft.saved.guest);
    let on_disk = on_disk.map(|guest| ["On disk: Member", "On disk: Guest"][usize::from(guest)]);
    let guest = kit::Checkbox::new("party-hand-guest", "Guest", guest)
        .on_click(kit::clicked(cx, move |root| {
            root.app.party.by_hand.set_guest(!guest)
        }));
    kit::v_flex()
        .child(text(Field::Name, None))
        .child(
            kit::flex_row()
                .gap(M)
                .items_start()
                .child(number(Field::Level))
                .child(text(Field::Class, None).flex_grow(2.).flex_basis(M).min_w_0()),
        )
        .children(draft.locked.clone().map(kit::help))
        .child(line([Field::ArmorClass, Field::MaxHp, Field::Initiative]))
        .child(line([Field::Perception, Field::Insight, Field::Investigation]))
        .child(
            kit::v_flex()
                .gap(XS)
                .child(guest)
                .children(on_disk.map(kit::secondary_text))
                .child(kit::help(
                    "Guest is only a label here and in encounters. Delete the character when the player leaves.",
                )),
        )
}
