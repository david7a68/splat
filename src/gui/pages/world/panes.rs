//! The World page's larger part: a note, a new note, an NPC, a repair, or the checks.
use super::{SplatRoot, act, footer::page_acts, on_key, on_words};
use crate::design::Save;
use crate::gui::theme::Density;
use crate::gui::{icons, kit, theme};
use crate::lookup::{ContentIndex, GeneratedCard};
use crate::persistence::Campaign;
use crate::world::page::{CardAct, Layout, NewForm, Pane};
use crate::world::{SuggestedPlace, WorldType};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div, px,
};
use uuid::Uuid;

pub(super) fn render(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &ContentIndex,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let page = &root.app.world_page;
    let npc = page.held_name().map(str::to_owned);
    let form = page.held_form().map(|form| form.title().to_owned());
    let held = npc.is_some() || form.is_some();
    let pane = match root.app.world_page.pane(index) {
        Pane::Canvases => {
            return crate::gui::pages::canvas::render(
                root,
                root.page_width(window, cx),
                window,
                cx,
            );
        }
        Pane::Repair => repair(root, campaign, window, cx),
        Pane::Creation => creation(root, index, window, cx),
        Pane::Checks(view) => {
            let footer = page_acts(root, None, cx);
            super::checks::render(root, campaign, index, view, footer, cx)
        }
        Pane::Note(at) => super::reader::render(root, campaign, index, at, window, cx),
        Pane::Empty => empty(root, cx),
    };
    kit::v_flex()
        .size_full()
        .children(npc.map(|name| {
            let show = kit::Link::new("world-held-show", "Show")
                .on_click(kit::clicked(cx, |root| root.app.world_page.open_held()));
            kit::npc_card::held_row(crate::world::UNSAVED_NPC, &name, show)
        }))
        .children(form.map(|name| {
            let show = kit::Link::new("world-held-form", "Show").name("Show the new note");
            let show = show.on_click(kit::clicked(cx, |root| {
                root.app.world_page.open_held_form();
            }));
            kit::npc_card::held_row("Unsaved note", &name, show)
        }))
        .children(held.then(|| kit::rule().mb(theme::S)))
        .child(div().flex_1().min_h_0().child(pane))
        .into_any_element()
}

fn pane(
    id: impl Into<gpui::ElementId>,
    footer: Vec<AnyElement>,
    body: impl IntoElement,
) -> AnyElement {
    let pane = kit::Pane::form(id, &super::detail_scope()).messages(footer);
    pane.child(div().w_full().pl(theme::S).child(body))
        .into_any_element()
}

fn empty(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let footer = page_acts(root, None, cx);
    let (title, help) = match root.app.world_page.at.layout {
        Layout::Storylines => (
            "Storylines",
            "Choose New, then Storyline, or use Make storyline on a session task.",
        ),
        Layout::Reminders => (
            "No reminders here",
            "Under Reminders in a storyline, type a line like “- [[Court]]: Ask about the seal.”",
        ),
        _ => (
            "No note open",
            "Choose one from the list, or make a new one.",
        ),
    };
    pane(
        "world-empty",
        footer,
        kit::empty_state(icons::WORLD, title, help, None::<AnyElement>),
    )
}

fn creation(
    root: &mut SplatRoot,
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let footer = page_acts(root, None, cx);
    let page = &mut root.app.world_page;
    let focus = page.take_focus_new_name();
    let shortcut = root.pages.save.on_page();
    let body = if let Some(form) = page.new_form() {
        new_form(form, (focus, shortcut), index, window, cx)
    } else if let Some(card) = page.card() {
        let copied = root.pages.world.marker.as_ref();
        let copied = copied.and_then(kit::Copied::owner).copied();
        let copied = copied.is_some() && copied == root.app.campaigns.active_id();
        card_view(
            card.current(),
            card.can_undo(),
            (shortcut, copied),
            index,
            cx,
        )
    } else {
        return div().into_any_element();
    };
    let column = kit::v_flex().max_w(theme::FORM_WIDTH + px(160.0));
    pane("world-creation", footer, column.child(body))
}

fn suggested_place(
    place: Option<&SuggestedPlace>,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
    set: impl Fn(&mut SplatRoot, Option<SuggestedPlace>) + Clone + 'static,
) -> gpui::Div {
    let clear = set.clone();
    let menu = kit::world_type::place(
        "world-new-place",
        kit::world_type::Place::Suggested(place),
        index,
        super::reader::place_choices(Uuid::nil()),
        cx,
        move |root, place| {
            let index = root.app.lookup.index();
            let place = place.and_then(|place| SuggestedPlace::picked(index.as_deref()?, place));
            set(root, place);
        },
    );
    kit::h_flex()
        .w_full()
        .gap(theme::S)
        .child(kit::secondary_text("Place"))
        .child(div().flex_1().min_w_0().child(menu))
        .children(place.map(|_| {
            kit::Button::quiet("world-clear-proposed", "Clear place")
                .on_click(kit::clicked(cx, move |root| clear(root, None)))
        }))
}

fn new_form(
    form: &NewForm,
    (focus, shortcut): (bool, bool),
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = form.id;
    let kind = form.world_type();
    let plain = form.kind == "note";
    let (subject, label) = match kind.definition().filter(|_| !plain) {
        Some(definition) => (definition.label, definition.command),
        None => ("note", "Create note"),
    };
    let path = crate::world::new_entry_path(Some(index), &form.name, &kind);
    let existing = index
        .campaign
        .as_ref()
        .and_then(|campaign| index.campaign_file(campaign.id, &path))
        .filter(|&at| crate::world::is_world(&index.items[at]))
        .map(|at| index.items[at].entry.id);
    let destination = if form.name.trim().is_empty() {
        Err("Type a name first.".to_owned())
    } else {
        match crate::world::entry_path_problem(index, &path) {
            Some(reason) => Err(reason),
            None => Ok(path),
        }
    };
    let enter = |cx: &mut Context<SplatRoot>| {
        on_key(cx, move |root, campaign, index, _, _| {
            root.app.world_page.create(campaign, index);
        })
    };
    // Words that the DM typed stay, in the row above the pane.
    let escape = |cx: &mut Context<SplatRoot>| {
        on_key(cx, move |root, _, _, _, _| root.app.world_page.leave_pane())
    };
    let create = kit::Button::primary("world-create", label)
        .key_when("Ctrl+S", shortcut)
        .on_click(act(cx, move |root, campaign, index, _, _| {
            root.app.world_page.create(campaign, index);
        }));
    let cancel = if form.touched() { "Discard" } else { "Cancel" };
    let cancel = kit::Button::quiet("world-new-cancel", cancel)
        .on_click(kit::clicked(cx, |root| root.app.world_page.discard_form()));
    let field = |part: &str| SharedString::from(format!("world-new-{part}-{id}"));
    let name = kit::TextField::new(field("name"), form.name.clone())
        .name("Name")
        .focus(focus)
        .on_change(on_words(cx, move |root, words| {
            let page = &mut root.app.world_page;
            page.edit_form(|form| words.clone_into(&mut form.name));
        }))
        .on_enter(enter(cx))
        .on_escape(escape(cx));
    let mut column = kit::v_flex()
        .w_full()
        .max_w(theme::FORM_WIDTH)
        .child(kit::heading(
            kit::Heading::Panel(&format!("New {subject}")),
            true,
        ));
    column = column.child(kit::field("Name", None, None, name));
    if plain {
        let set = move |root: &mut SplatRoot, words: &str| {
            let page = &mut root.app.world_page;
            page.edit_form(|form| words.clone_into(&mut form.note_type));
        };
        let field = kit::TextField::new(field("type"), form.note_type.clone())
            .name("Type (optional)")
            .on_change(on_words(cx, set))
            .on_enter(enter(cx))
            .on_escape(escape(cx));
        let types = kit::world_type::menu_for(
            "world-new-types",
            kit::world_type::Action::Field(Box::new(field)),
            window,
            cx,
            move |root, kind, _, _| {
                set(root, kind.as_str());
                kit::Answer::Took
            },
        );
        column = column
            .child(kit::field("Type (optional)", None, None, types))
            .child(kit::help("Choose a type, enter your own or leave this blank for a plain note. For a quest, choose Storyline under Type. You can also start with New → Storyline."));
    }
    let place = (!kind.is_none()).then(|| {
        suggested_place(form.place.as_ref(), index, cx, move |root, place| {
            let page = &mut root.app.world_page;
            page.edit_form(|form| form.place = place);
        })
    });
    column
        .children(place)
        .children(crate::world::template_hint(index, &kind).map(kit::secondary_text))
        .children(existing.map(|note| {
            kit::Link::new("world-new-existing", "Open existing note").on_click(act(
                cx,
                move |root, _, index, _, _| {
                    if index.position(note).is_some() {
                        root.app.world_page.press_note(note);
                    }
                },
            ))
        }))
        .child(kit::button::create_actions(cancel, create, destination).pt(theme::S))
        .into_any_element()
}

fn card_view(
    card: &GeneratedCard,
    can_undo: bool,
    (shortcut, copied): (bool, bool),
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let act_on = |cx: &mut Context<SplatRoot>, card_act: CardAct| {
        act::<gpui::ClickEvent>(cx, move |root, campaign, index, _, _| {
            root.app.world_page.card_act(card_act, campaign, index);
        })
    };
    let destination = crate::world::npc_destination(Some(index), &card.npc.name);
    let entity = cx.entity().downgrade();
    let place = suggested_place(card.place.as_deref(), index, cx, |root, place| {
        let page = &mut root.app.world_page;
        page.edit_card(|card| card.place = place.map(std::sync::Arc::new));
    });
    let template = crate::world::template_hint(index, &WorldType::NPC);
    let parts = kit::npc_card::npc_parts(
        ("world-npc-name".into(), "world-npc-reroll".into()),
        &card.npc,
        &destination,
        on_words(cx, |root, words| {
            let page = &mut root.app.world_page;
            page.edit_card(|card| words.clone_into(&mut card.npc.name));
        }),
        on_key(cx, |root, campaign, index, _, _| {
            root.app.world_page.card_act(CardAct::Save, campaign, index);
        }),
        move |at| {
            let entity = entity.clone();
            Box::new(move |words, _, cx| {
                let _ = entity.update(cx, |root, cx| {
                    let page = &mut root.app.world_page;
                    page.edit_card(|card| card.npc.edit_attribute(at, words));
                    cx.notify();
                });
            })
        },
        |part| act_on(cx, CardAct::Reroll(part)),
    );
    let ids = ["save", "again", "discard", "undo-reroll"];
    let actions = kit::npc_card::actions(
        ids.map(|part| SharedString::from(format!("world-card-{part}")).into()),
        &destination,
        shortcut,
        act_on(cx, CardAct::Save),
        act_on(cx, CardAct::Again),
        act_on(cx, CardAct::Discard),
        can_undo.then(|| act_on(cx, CardAct::UndoReroll)),
    );
    let sources = kit::npc_card::sources(
        ("world-card-source", "world-card-problem"),
        &card.sources,
        &card.problems,
        cx,
        open_note,
    );
    let own_names = sources.is_empty();
    let names = own_names.then(|| {
        kit::Button::quiet("world-copy-marker", crate::lookup::COPY_MARKER)
            .copied(copied)
            .density(Density::Read)
            .hint(crate::lookup::NAMES_MARKER)
            .on_click(act(cx, |root, campaign, _, window, cx| {
                let marker = crate::lookup::NAMES_MARKER.to_owned();
                let copied = kit::Copied::write(campaign.id, marker, window, cx);
                root.pages.world.marker = Some(copied);
            }))
            .into_any_element()
    });
    kit::v_flex()
        .gap(theme::XS)
        .max_w(theme::READER_MEASURE)
        .child(kit::group_heading("Generated NPC", 0, true))
        .child(place)
        .children(template.map(kit::secondary_text))
        .children(parts)
        .child(kit::npc_card::controls(&destination, actions, names))
        .children(own_names.then(|| kit::help(crate::lookup::OWN_NAMES_HELP)))
        .children(sources)
        .into_any_element()
}

pub(crate) fn open_note(root: &mut SplatRoot, path: &str) {
    crate::markdown_view::send_note_link(&root.ctx, path.to_owned(), None);
}

/// The name of a file, its folder, and `links` to open it.
fn file_head(path: &str, links: impl IntoIterator<Item = AnyElement>) -> gpui::Div {
    let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
    let folder = (!folder.is_empty()).then(|| kit::secondary_text(format!("{folder}/")));
    kit::v_flex()
        .gap(theme::S)
        .child(kit::text(
            theme::Type::Display,
            theme::colors().text,
            file.to_owned(),
        ))
        .child(
            kit::wrapping_row()
                .gap(theme::S)
                .children(folder)
                .children(links),
        )
}

fn repair(
    root: &mut SplatRoot,
    campaign: &Campaign,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let footer = page_acts(root, None, cx);
    let Some(repair) = root.app.world_page.open_repair() else {
        return div().into_any_element();
    };
    let path = campaign.path.join(&repair.path);
    let close = kit::Button::quiet("world-repair-close", "Close note")
        .on_click(kit::clicked(cx, |root| root.app.world_page.close_repair()));
    let head = file_head(
        &repair.path,
        [
            kit::OpenFile::Edit(path.clone())
                .link("world-repair-edit")
                .into_any_element(),
            kit::OpenFile::Show(path)
                .link("world-repair-show")
                .into_any_element(),
            close.into_any_element(),
        ],
    );
    let text = SharedString::from(repair.draft.as_str().to_owned());
    let key = format!("world-repair-{}-{}", campaign.id, repair.path);
    if let Some(disk) = repair.disk.clone() {
        let message = conflict_message(
            "This note changed on disk. Your draft is safe until you choose.",
            "world",
            text.clone(),
            true,
            None,
            cx,
            |root, campaign, overwrite| {
                if overwrite {
                    root.app.world_page.save_repair(campaign, true);
                } else {
                    root.app.world_page.reload_repair();
                }
            },
        );
        let compare = SharedString::from(format!("{key}-compare"));
        let compare = kit::DraftComparison::new(compare, text, disk).source();
        let height = window.viewport_size().height * 0.52;
        let column = head.child(message).child(div().h(height).child(compare));
        return pane("world-repair", footer, column);
    }
    let (problem, line) = crate::world::repair::refusal(campaign, &repair.path, &repair.draft);
    let (dirty, failed) = (repair.dirty(), repair.failed.clone());
    let kept = root.pages.world.repair_editor.as_ref();
    let handle = match kept.filter(|(kept, _)| *kept == key) {
        Some((_, handle)) => handle.clone(),
        None => {
            let handle = kit::EditorHandle::new("", window, cx);
            root.pages.world.repair_editor = Some((key.clone(), handle.clone()));
            handle
        }
    };
    let editor = kit::TextEditor::new(SharedString::from(format!("{key}-text")), text)
        .name("Repair text")
        .handle(&handle)
        .mono()
        .fill()
        .on_change(on_words(cx, |root, words| {
            root.app.world_page.edit_repair(words);
        }));
    // The bar says why a changed draft cannot be saved. The fault of the file itself shows here.
    let why = failed
        .clone()
        .or_else(|| problem.clone().filter(|_| !dirty));
    let save = Save {
        changed: dirty,
        wrong: problem.map(Into::into),
        failed: failed.is_some(),
        ..Save::default()
    };
    let bar = kit::SaveBar::new("world-repair", "Save repaired note", &save)
        .key(root.pages.save.on_page())
        .on_save(act(cx, |root, campaign, _, _, _| {
            root.app.world_page.save_repair(campaign, false);
        }))
        .on_discard(kit::clicked(cx, |root| {
            root.app.world_page.reload_repair();
        }));
    let go = line.map(|number| {
        let label = format!("Go to line {number}");
        kit::button::line([kit::Button::quiet("world-repair-line", label).on_click(
            move |_, window, cx| {
                let words = handle.shown_words(cx);
                let lines = words.split_inclusive('\n').take(number.saturating_sub(1));
                handle.set_caret(lines.map(str::len).sum(), cx);
                handle.focus(window, cx);
            },
        )])
    });
    let controls = kit::v_flex()
        .pl(theme::S)
        .gap(theme::S)
        .child(bar)
        .children(why.map(|why| kit::Message::new(kit::Tone::Error, why)))
        .children(go)
        .children(footer);
    let editor = div()
        .flex_1()
        .min_h(px(120.0))
        .ml(theme::S)
        .mr(theme::SCROLL_BAR_WIDTH)
        .child(editor);
    kit::Pane::form("world-repair", &super::detail_scope())
        .fixed()
        .child(
            kit::v_flex()
                .size_full()
                .gap(theme::S)
                .child(kit::scroll::scroll_column("world-repair-heading", head.pl(theme::S)).fit())
                .child(editor)
                .child(kit::scroll::scroll_column("world-repair-actions", controls).fit()),
        )
        .note_column()
        .into_any_element()
}

/// Both versions of a changed file: copy the draft, take the file, or overwrite it. `ask` puts a
/// question before an overwrite that has no Undo.
pub(super) fn conflict_message(
    words: impl Into<SharedString>,
    id: &str,
    draft: impl Into<SharedString>,
    ask: bool,
    first: Option<kit::Button>,
    cx: &mut Context<SplatRoot>,
    choose: impl Fn(&mut SplatRoot, &Campaign, bool) + Clone + 'static,
) -> kit::Message {
    let part = |part: &str| SharedString::from(format!("{id}-conflict-{part}"));
    let button =
        |name: &str, label| kit::Button::secondary(part(name), label).density(Density::Read);
    let press = |overwrite, cx: &mut Context<SplatRoot>| {
        let choose = choose.clone();
        act::<gpui::ClickEvent>(cx, move |root, campaign, _, _, _| {
            choose(root, campaign, overwrite);
        })
    };
    let overwrite = button("overwrite", crate::design::OVERWRITE_DRAFT);
    let mut message = kit::Message::new(kit::Tone::Warning, words).copy_draft(part("copy"), draft);
    if let Some(first) = first {
        message = message.action(first);
    }
    let message =
        message.action(button("reload", crate::design::RELOAD_DRAFT).on_click(press(false, cx)));
    if ask {
        let replace = kit::MenuItem::new("Replace file")
            .destructive()
            .on_click(press(true, cx));
        message.action(
            kit::MenuButton::new(part("confirm"), overwrite)
                .heading("You cannot undo this.")
                .item(kit::MenuItem::new("Cancel").on_click(|_, _, _| {}))
                .item(replace),
        )
    } else {
        message.action(overwrite.on_click(press(true, cx)))
    }
}
