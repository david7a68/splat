//! The form of a party member made by hand.
use crate::gui::theme::{self, Density, M, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, div, px};
use splat_party::members::{Draft, Field, Form, SAVE_OR_DISCARD};

/// Both Add controls send the next keystroke to Name.
pub(super) fn add(root: &mut SplatRoot) {
    root.pages.party.inventory.focus = false;
    let hand = &mut root.app.party.by_hand;
    hand.add();
    root.pages.party.focus_name = !hand.dirty();
}

pub(crate) fn save_key(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    let save = root.app.party.by_hand.save_state();
    if !root.pages.party.reviewing && save.is_some_and(|save| save.can_save()) {
        root.app.party.save_character();
        cx.notify();
    }
}

fn named(part: &str, key: &str) -> ElementId {
    ElementId::Name(format!("party-hand-{part}:{key}").into())
}

/// The pane, or `None` while no form is open.
pub(super) fn pane(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let draft = root.app.party.by_hand.form.clone()?;
    let mut save = root.app.party.by_hand.save_state()?;
    let new = draft.of.is_none();
    if new && !draft.dirty() && save.wrong.is_some() {
        save.waits = Some("Name, level, armor class and maximum HP are required.".into());
    }
    let key = draft.key();
    let focus_name = std::mem::take(&mut root.pages.party.focus_name) && new;
    let bar = kit::SaveBar::new("party-hand", "Save character", &save)
        .key(root.pages.save.on_page())
        .on_save(kit::clicked(cx, |root| root.app.party.save_character()))
        .on_discard(kit::clicked(cx, |root| root.app.party.by_hand.discard()));
    let bar = if new {
        bar.on_cancel(kit::clicked(cx, |root| root.app.party.by_hand.cancel()))
    } else {
        bar
    };
    let hand = &root.app.party.by_hand;
    let disk = draft.id().filter(|_| save.conflict);
    let disk = disk.and_then(|id| Some(&hand.member(id)?.form));
    let conflict = save.conflict.then(|| {
        let twice = draft.id().is_some_and(|id| hand.copies(id));
        let (words, keep) = if twice {
            (splat_party::members::two_notes(&draft.saved.name), false)
        } else if disk.is_some() {
            let words = "The note changed. Keep your edits on the new note, or load the file.";
            (words.to_owned(), true)
        } else {
            let words = "The note is gone. Keep your edits to save the character again.";
            (words.to_owned(), true)
        };
        let message = kit::Message::new(kit::Tone::Warning, words).actions_under();
        let keep = keep.then(|| {
            kit::Button::secondary("party-hand-keep", "Keep my edits")
                .on_click(kit::clicked(cx, |root| root.app.party.by_hand.keep_edits()))
        });
        let load = if disk.is_some() {
            "Load the file"
        } else {
            "Discard my edits"
        };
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
    let fields = fields(&draft, disk, focus_name, cx);
    let column = kit::v_flex()
        .gap(XS)
        .child(kit::target(heading(root, &draft, cx), "party-hand-heading"))
        .child(bar);
    let column = kit::UndoScope::new(named("form", &key))
        .surface(column)
        .children(error)
        .children(conflict)
        .child(div().flex_1().min_h_0().child(kit::scroll_column(
            named("scroll", &key),
            kit::v_flex().pt(S).child(fields),
        )))
        .size_full()
        .max_w(theme::READER_MEASURE);
    Some(column.into_any_element())
}

fn heading(root: &SplatRoot, draft: &Draft, cx: &Context<SplatRoot>) -> gpui::Div {
    use splat_party::party_bar::HpFrom;
    let c = colors();
    let party = &root.app.party;
    let size = px(splat_party::party::SHEET_PORTRAIT);
    let member = draft.id().and_then(|id| party.by_hand.member(id));
    let title = if draft.of.is_some() {
        &draft.saved.name
    } else {
        super::NEW_CHARACTER
    };
    let picture = if draft.of.is_some() {
        kit::portrait(member.and_then(|m| m.portrait.as_deref()), title, size)
    } else {
        let icon = kit::icon(icons::PARTY, Type::Title, c.muted);
        kit::h_flex().size(size).justify_center().child(icon)
    };
    let mut kind = "Made by hand".to_owned();
    if let Some(member) = member {
        let max = member.facts.max_hp;
        let now = party.current_hp(&root.pages.party.fight, member.id, max, max, 0);
        if let (Some(source), Some(hp)) = (now.from.words(), now.hp) {
            kind += &format!(" · Current HP {hp}");
            if now.from == HpFrom::Fight {
                kind += &format!(" from {source}");
            }
        }
    }
    let conditions = draft.id().map(|id| super::conditions(root, id, None));
    let words = kit::v_flex()
        .flex_1()
        .min_w_0()
        .child(kit::text::one_line(Type::Title, c.text, title.to_owned()))
        .child(kit::secondary_text(kind))
        .children(conditions.into_iter().flatten().map(kit::secondary_text));
    let delete = draft.id().map(|id| {
        kit::Button::quiet("party-hand-delete", "Delete character")
            .name(format!("Delete {}", draft.saved.name))
            .blocked(draft.dirty().then_some(SAVE_OR_DISCARD))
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

/// The values. `disk` is the changed note's: each field that differs shows both.
fn fields(
    draft: &Draft,
    disk: Option<&Form>,
    focus_name: bool,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let key = draft.key();
    let text = |field: Field, width: Option<Pixels>| {
        let mine = draft.form.value(field);
        let id = named(field.label(), &key);
        let mut input = kit::TextField::new(id, mine.clone())
            .name(field.label())
            .focus(focus_name && field == Field::Name)
            // With two classes, the class and level show what the note holds.
            .disabled(draft.locked.is_some() && matches!(field, Field::Level | Field::Class))
            .on_change(kit::on_edit(cx, move |root, words: &str| {
                root.app.party.by_hand.edit(field, words);
            }));
        if let Some(width) = width {
            input = input.width(width);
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
                    "A guest stays in the party and counts toward encounter budgets until you remove them.",
                )),
        )
}
