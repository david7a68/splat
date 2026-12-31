//! The creature form beside the roster, and the choice after an outside change.

use super::*;
use crate::design::DraftChoice;
use crate::gui::theme::{Density, SCROLL_BAR_WIDTH, XXL};
use gpui::px;
use splat_encounters_ui::encounters::{CopyTo, CreatureDraft, CreatureField, DiskView};

pub(super) fn pane(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    if let Some(disk) = root.app.encounters.creature_disk() {
        return self::disk("creature-disk", &disk, None, cx);
    }
    let page = &mut root.app.encounters;
    let focus = page.creature_mut().and_then(|form| form.focus.take());
    let (warning, target) = (page.creature_name_warning(), page.copy_target());
    let page = &root.app.encounters;
    let Some(form) = page.creature_form() else {
        return div().into_any_element();
    };
    let title = match form.copy_of() {
        Some(from) => format!("Copy of {from}"),
        None if form.is_new() => "New creature".to_owned(),
        None => "This campaign’s creature".to_owned(),
    };
    let help = match (&target, form.copy_of()) {
        (Some(CopyTo::Row(_)), Some(from)) => Some(format!(
            "Save creature replaces {from} in the row marked “Copy goes here”. Closing leaves no copy."
        )),
        (Some(CopyTo::NewRow), _) => {
            Some("Save creature adds the copy to the roster as a new enemy.".into())
        }
        (Some(CopyTo::Choose), _) => Some(
            "The original row is unavailable. Restore it or use a new row for this copy.".into(),
        ),
        _ if form.is_new() => {
            let chosen = page.add_destinations().into_iter().find(|(.., on)| *on);
            let place = chosen.map_or_else(|| "the roster".to_owned(), |(_, name, _)| name);
            Some(format!("Save creature adds it to {place}."))
        }
        _ => None,
    };
    let new_row = (target == Some(CopyTo::Choose)).then(|| {
        let press = page_act(cx, |page| page.copy_to_new_row());
        let button = kit::Button::secondary("creature-new-row", "Use a new row");
        kit::h_flex().child(button.density(Density::Read).on_click(press))
    });
    let changed = form.dirty();
    let save = crate::design::Save {
        changed,
        wrong: form.stats().err().map(Into::into),
        waits: new_row
            .is_some()
            .then(|| "Choose a row for this copy first.".into()),
        failed: form.error.is_some(),
        ..Default::default()
    };
    let close =
        |cx: &mut Context<SplatRoot>| press(cx, |root| root.app.encounters.close_creature());
    let bar = kit::SaveBar::new("creature", "Save creature", &save)
        .local_draft()
        .key(save_target(root) == Some(SaveTarget::Creature))
        .on_save(kit::clicked(cx, |root| {
            super::save(root, SaveTarget::Creature)
        }))
        .discard_words("Discard creature changes")
        .on_discard(close(cx));
    let back = (!changed).then(|| {
        kit::Button::quiet("creature-done", "Participants")
            .icon(icons::HISTORY_BACK)
            .name("Back to participants")
            .density(Density::Read)
            .on_click(close(cx))
    });
    let title = kit::text(Type::Heading, colors().text, title);
    let title = kit::h_flex()
        .min_h(Density::Read.control())
        .child(div().flex_1().child(title))
        .children(back);
    let key = form.object();
    let mut pane = kit::Pane::new(name_id(format!("creature-pane:{key}")))
        .child(fields(&key, form, focus, warning, cx));
    if let Some(error) = &form.error {
        pane = pane.footer(kit::Message::new(kit::Tone::Error, error.clone()));
    } else if let Some(path) = form.alternate_path() {
        pane = pane.footer(kit::help(format!("Save creature will create {path}.")));
    }
    let leave = kit::on_act(cx, |root| {
        let page = &mut root.app.encounters;
        if page.creature_dirty() {
            page.acts.refuse(crate::design::Unsaved::Creature.reason());
        } else {
            page.close_creature();
        }
    });
    kit::pane_step::page_form(super::super::save::scope(SaveTarget::Creature), leave)
        .size_full()
        .gap(XS)
        .child(title)
        .children(help.map(kit::help))
        .children(new_row)
        .child(div().pr(SCROLL_BAR_WIDTH).child(bar))
        .child(div().flex_1().min_h_0().child(pane))
        .into_any_element()
}

fn fields(
    key: &str,
    form: &CreatureDraft,
    focus: Option<CreatureField>,
    warning: Option<String>,
    cx: &mut Context<SplatRoot>,
) -> Div {
    use CreatureField::{ArmorClass, Body, Cr, Hp, Initiative, Name};
    type Write = Box<dyn Fn(&str, &mut Window, &mut gpui::App)>;
    let write = |cx: &mut Context<SplatRoot>, field: CreatureField| -> Write {
        Box::new(kit::on_edit(
            cx,
            move |root: &mut SplatRoot, words: &str| {
                let Some(form) = root.app.encounters.creature_mut() else {
                    return;
                };
                let fields = &mut form.fields;
                let value = match field {
                    Name => &mut fields.name,
                    Hp => &mut fields.hp,
                    ArmorClass => &mut fields.armor_class,
                    Initiative => &mut fields.initiative,
                    Cr => &mut fields.cr,
                    Body => &mut fields.body,
                };
                words.clone_into(value);
                form.error = None;
            },
        ))
    };
    let now = &form.fields;
    let name = kit::TextField::new(name_id(format!("creature-name:{key}")), now.name.clone())
        .name("Name")
        .placeholder("Name")
        .focus_selected(focus == Some(Name))
        .on_change(write(cx, Name));
    let warning = warning.map(|words| kit::Message::new(kit::Tone::Warning, words));
    let mut numbers = kit::flex_row().gap(S);
    for (field, label, name, hint, value) in [
        (Hp, "Hit points", "Hit points", "HP", &now.hp),
        (
            ArmorClass,
            "Armor class",
            "Armor class",
            "AC",
            &now.armor_class,
        ),
        (
            Initiative,
            "Initiative",
            "Initiative bonus",
            "+0",
            &now.initiative,
        ),
        (Cr, "CR", "Challenge rating", "CR", &now.cr),
    ] {
        let id = name_id(format!("creature-{field:?}:{key}"));
        let input = kit::TextField::new(id, value.clone())
            .name(name)
            .placeholder(hint)
            .width(px(56.0))
            .focus_selected(focus == Some(field))
            .on_change(write(cx, field));
        numbers = numbers.child(kit::field(label, None, None, input));
    }
    let text = kit::TextEditor::new(name_id(format!("creature-text:{key}")), now.body.clone())
        .name("Creature text")
        .mono()
        .rows(12)
        .follow_links(None)
        .on_change(write(cx, Body));
    let section = name_id(format!("creature-text-section:{key}"));
    kit::v_flex()
        .gap(XS)
        .child(kit::field("Name", None, None, name))
        .children(warning)
        .child(numbers)
        .child(kit::QuietSection::new(section, "Its text, as Markdown").child(text))
}

/// A draft whose file changed outside Splat: keep the draft, or take the file.
pub(super) fn disk(
    id: &'static str,
    disk: &DiskView,
    owner: Option<Uuid>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let edit = disk.differences.is_err();
    let shown = owner.is_none().then(|| disk.clone());
    let choose = kit::on_edit(cx, move |root: &mut SplatRoot, choice: &DraftChoice| {
        let page = &mut root.app.encounters;
        if shown.is_some() && page.creature_disk() != shown {
            return;
        }
        let keep = *choice == DraftChoice::Keep;
        match owner {
            _ if keep && edit => page.edit_conflict(owner),
            Some(id) => page.disk_choice(id, keep),
            None if keep => page.keep_creature(),
            None => page.take_disk_creature(),
        }
    });
    let risk = match &disk.disk {
        Some((path, _)) if owner.is_none() && !edit => {
            kit::message::DraftRisk::WriteTo(path.clone().into())
        }
        Some(_) if !edit => kit::message::DraftRisk::Write,
        _ => kit::message::DraftRisk::Undo,
    };
    let warn = |words: &String| kit::Message::new(kit::Tone::Warning, words.clone());
    let (last, facts) = disk.facts.split_last().expect("a fact");
    let mut choices = warn(last);
    if let Err(why) = &disk.differences {
        choices = choices.detail(kit::secondary_text(format!("Cannot compare yet. {why}")));
    }
    let choices = choices
        .copy_draft(format!("{id}-copy"), disk.copy_text())
        .draft_choices(
            (name_id(format!("{id}-keep")), disk.keep),
            (name_id(format!("{id}-lose")), disk.lose.clone()),
            risk,
            choose,
        );
    let mut block = kit::v_flex()
        .gap(S)
        .children(
            disk.error
                .as_ref()
                .map(|error| kit::Message::new(kit::Tone::Error, error.clone())),
        )
        .children(facts.iter().map(warn))
        .child(choices);
    let Ok(differences) = &disk.differences else {
        return kit::scroll_column(id, block).into_any_element();
    };
    if !differences.is_empty() {
        let c = colors();
        let title = kit::text::group_label("What differs", 0);
        let row = |(label, words): &(String, String)| {
            let label = kit::text(Type::Strong, c.text, label.clone());
            let words = kit::text(Type::Body, c.text, words.clone());
            kit::flex_row()
                .items_start()
                .child(div().flex_none().w(XXL * 3.0 + S).child(label))
                .child(div().flex_1().min_w_0().child(words))
        };
        let rows = differences.iter().map(row);
        block = block.child(kit::v_flex().pt(S).child(title).children(rows));
    }
    if let Some((_, text)) = &disk.disk {
        block = block.children(disk.effect.clone().map(kit::body_text));
        let comparison = name_id(format!("{id}-comparison"));
        let comparison = kit::DraftComparison::new(comparison, disk.draft.clone(), text.clone())
            .file_first()
            .compare(DiskView::compare)
            .source();
        let section =
            kit::QuietSection::new(name_id(format!("{id}-source")), "Compare source text")
                .child(kit::help(
                    "This includes differences in spacing and formatting.",
                ))
                .children_when_open(move |window, _| {
                    let reserve = Density::Read.row() * 9.0;
                    let height = (window.viewport_size().height - reserve).max(reserve);
                    let shown = div().h(height).child(comparison);
                    vec![kit::target(shown, "Encounter comparison").into_any_element()]
                });
        block = block.child(section);
    }
    kit::scroll_column(id, block).into_any_element()
}
