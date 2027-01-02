//! The World page's larger part: a note, a new note, an NPC, a repair, or the checks.
use super::{SplatRoot, act, footer::page_acts, on_key};
use crate::design::{DraftChoice, OVERWRITE_DRAFT, RELOAD_DRAFT, Save};
use crate::gui::theme::Density;
use crate::gui::{icons, kit, theme};
use crate::lookup::{ContentIndex, GeneratedCard};
use crate::persistence::Campaign;
use crate::world::page::{CardAct, Layout, NewForm, Pane};
use crate::world::{SuggestedPlace, WorldType};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div, px,
};
use std::sync::Arc;
use uuid::Uuid;

pub(super) fn render(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &Arc<ContentIndex>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let pane = match root.app.world_page.pane(index) {
        Pane::Canvases => {
            let width = root.page_width(window, cx);
            return crate::gui::pages::canvas::render(root, width, window, cx);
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
        .child(kit::pane_step::reader(div().flex_1().min_h_0().child(pane)))
        .into_any_element()
}

fn pane(
    id: impl Into<gpui::ElementId>,
    footer: Vec<AnyElement>,
    body: impl IntoElement,
) -> AnyElement {
    let pane = kit::Pane::new(id).messages(footer);
    pane.child(div().w_full().pl(theme::S).child(body))
        .into_any_element()
}

fn empty(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let footer = page_acts(root, None, cx);
    let at = &root.app.world_page.at;
    let asked = !at.search.trim().is_empty() || !at.filter.is_empty();
    let (title, help) = match at.layout {
        _ if asked && root.pages.world.list.is_empty() => {
            ("No note open", "Change the search or filters to see notes.")
        }
        Layout::Storylines => (
            "No storyline open",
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
    let leave = kit::on_act(cx, |root| root.app.world_page.leave_pane());
    let warning = root.app.lookup.error.as_ref().map(|why| {
        let retry = kit::Button::secondary("world-creation-retry", "Try again")
            .on_click(kit::clicked(cx, |root| root.app.lookup.read_again()));
        kit::Message::new(
            kit::Tone::Warning,
            "Splat could not read the latest files. Later edits may stay in a draft.",
        )
        .detail(kit::secondary_text(why.clone()))
        .action(retry)
    });
    let column =
        kit::pane_step::page_form(Default::default(), leave).max_w(theme::FORM_WIDTH + px(160.0));
    pane(
        "world-creation",
        footer,
        column.gap(theme::S).children(warning).child(body),
    )
}

fn suggested_place(
    place: Option<&SuggestedPlace>,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
    set: impl Fn(&mut SplatRoot, Option<SuggestedPlace>) + Clone + 'static,
) -> gpui::Div {
    const PLACE: &str = "world-new-place";
    let clear = set.clone();
    let menu = kit::world_type::place(
        PLACE,
        kit::world_type::Place::Suggested(place),
        index,
        super::reader::new_place_choices(Uuid::nil()),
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
        .child(div().flex_1().min_w_0().child(menu))
        .children(place.map(|_| {
            kit::Button::quiet("world-clear-proposed", "Clear place").on_click(cx.listener(
                move |root, _, window, cx| {
                    clear(root, None);
                    // Clear disappears. Keep the keyboard in the form, as the picker does.
                    kit::pane_step::request(PLACE.into(), window, cx);
                    cx.notify();
                },
            ))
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
    let enter = |cx: &mut Context<SplatRoot>| {
        on_key(cx, move |root, campaign, index, _, _| {
            root.app
                .world_page
                .create(campaign, index, root.app.lookup.index_read());
        })
    };
    let create = kit::Button::primary("world-create", label)
        .key_when("Ctrl+S", shortcut)
        .on_click(act(cx, move |root, campaign, index, _, _| {
            root.app
                .world_page
                .create(campaign, index, root.app.lookup.index_read());
        }));
    let cancel = if form.touched() { "Discard" } else { "Cancel" };
    let cancel = kit::Button::quiet("world-new-cancel", cancel)
        .on_click(kit::clicked(cx, |root| root.app.world_page.discard_form()));
    let field = |part: &str| SharedString::from(format!("world-new-{part}-{id}"));
    let name = kit::TextField::new(field("name"), form.name.clone())
        .name("Name")
        .focus(focus)
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            let page = &mut root.app.world_page;
            page.edit_form(|form| words.clone_into(&mut form.name));
        }))
        .on_enter(enter(cx));
    let title = format!("New {subject}");
    let mut column = kit::v_flex()
        .w_full()
        .max_w(theme::FORM_WIDTH)
        .child(kit::heading(theme::Type::Heading, title, true))
        .child(kit::field("Name", None, None, name));
    if plain {
        let set = move |root: &mut SplatRoot, words: &str| {
            let page = &mut root.app.world_page;
            page.edit_form(|form| words.clone_into(&mut form.note_type));
        };
        let field = kit::TextField::new(field("type"), form.note_type.clone())
            .name("Type (optional)")
            .on_change(kit::on_edit(cx, set))
            .on_enter(enter(cx));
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
            .child(kit::help(
                "Leave this blank for a plain note. For a quest, choose Storyline.",
            ));
    }
    let place = (!kind.is_none()).then(|| {
        let place = suggested_place(form.place.as_ref(), index, cx, move |root, place| {
            let page = &mut root.app.world_page;
            page.edit_form(|form| form.place = place);
        });
        kit::field("Place", None, None, place)
    });
    let existing = existing.map(|note| {
        kit::Button::quiet("world-new-existing", "Open existing note").on_click(act(
            cx,
            move |root, _, index, _, _| {
                if index.position(note).is_some() {
                    root.app.world_page.press_note(note);
                }
            },
        ))
    });
    let actions = if form.name.trim().is_empty() {
        let waits = crate::world::EMPTY_ENTRY_NAME;
        if form.touched() || form.tried {
            kit::button::create_actions(cancel, create, Err(waits.to_owned()))
        } else {
            let folder = crate::world::new_entry_path(Some(index), "x", &kind);
            let folder = folder
                .rsplit_once('/')
                .map(|(folder, _)| format!("{folder}/"));
            let folder = folder.unwrap_or_else(|| "the campaign folder".to_owned());
            kit::button::create_untried(cancel, create, (folder, waits))
        }
    } else {
        let destination = crate::world::destination(index, &form.name, &kind);
        kit::button::create_or(cancel, create, destination, existing)
    };
    column
        .children(place)
        .children(crate::world::template_hint(index, &kind).map(kit::secondary_text))
        .child(actions)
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
            root.app
                .world_page
                .card_act(card_act, campaign, index, root.app.lookup.index_read());
        })
    };
    let destination = crate::world::npc_destination(index, &card.npc.name);
    let entity = cx.entity().downgrade();
    let place = suggested_place(card.place.as_deref(), index, cx, |root, place| {
        let page = &mut root.app.world_page;
        page.edit_card(|card| card.place = place.map(std::sync::Arc::new));
    });
    let place = kit::h_flex()
        .gap(theme::S)
        .child(kit::secondary_text("Place"))
        .child(place.flex_1().min_w_0());
    let template = crate::world::template_hint(index, &WorldType::NPC);
    let parts = kit::npc_card::npc_parts(
        ("world-npc-name".into(), "world-npc-reroll".into(), false),
        &card.npc,
        &destination,
        kit::on_edit(cx, |root, words: &str| {
            let page = &mut root.app.world_page;
            page.edit_card(|card| words.clone_into(&mut card.npc.name));
        }),
        on_key(cx, |root, campaign, index, _, _| {
            root.app.world_page.card_act(
                CardAct::Save,
                campaign,
                index,
                root.app.lookup.index_read(),
            );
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
        kit::npc_card::SaveKey::on_card(shortcut),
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
    let (folder, file) = repair.path.rsplit_once('/').unwrap_or(("", &repair.path));
    let folder = (!folder.is_empty()).then(|| kit::secondary_text(format!("{folder}/")));
    let title = theme::Type::Display;
    let links = kit::wrapping_row()
        .gap(theme::S)
        .children(folder)
        .child(kit::OpenFile::Edit(path.clone()).link("world-repair-edit"))
        .child(kit::OpenFile::Show(path).link("world-repair-show"))
        .child(close);
    let leave = kit::on_act(cx, |root| root.app.world_page.close_repair());
    let head = kit::pane_step::form(Default::default(), leave)
        .gap(theme::S)
        .child(kit::text(title, theme::colors().text, file.to_owned()))
        .child(links);
    let leave = kit::on_act(cx, |root| root.app.world_page.close_repair());
    let form = kit::pane_step::page_form(Default::default(), leave);
    let text = SharedString::from(repair.draft.as_str().to_owned());
    let key = format!("world-repair-{}-{}", campaign.id, repair.path);
    if let Some((review, disk)) = repair.comparison() {
        // A refresh must close a confirmation opened on the previous comparison.
        let overwrite = SharedString::from(format!("world-conflict-overwrite-{review:?}"));
        let words = "This note changed on disk. Your draft is safe until you choose.";
        let message = kit::Message::new(kit::Tone::Warning, words)
            .copy_draft("world-conflict-copy", text.clone())
            .draft_choices(
                (overwrite, OVERWRITE_DRAFT),
                ("world-conflict-reload", RELOAD_DRAFT),
                kit::message::DraftRisk::Write,
                cx.listener(move |root, choice, _, cx| {
                    let Some(campaign) = root.app.campaigns.active_campaign() else {
                        return;
                    };
                    let page = &mut root.app.world_page;
                    match choice {
                        DraftChoice::Keep => page.save_repair(&campaign, Some(review)),
                        DraftChoice::Discard => page.reload_repair(&campaign, Some(review)),
                    }
                    cx.notify();
                }),
            );
        let compare = SharedString::from(format!("{key}-compare"));
        let compare = kit::DraftComparison::new(compare, text, disk.to_owned())
            .note_file()
            .source();
        let height = window.viewport_size().height * 0.52;
        let column = head.child(message).child(div().h(height).child(compare));
        return pane("world-repair", footer, form.child(column));
    }
    let (problem, line) = crate::world::repair::refusal(campaign, &repair.path, &repair.draft);
    let (dirty, failed) = (repair.dirty(), repair.failed().map(str::to_owned));
    let kept = root.pages.world.repair_editor.as_ref();
    let handle = match kept.filter(|(kept, _)| *kept == key) {
        Some((_, handle)) => handle.clone(),
        None => {
            let handle = kit::EditorHandle::new(window, cx);
            root.pages.world.repair_editor = Some((key.clone(), handle.clone()));
            handle
        }
    };
    let editor = kit::TextEditor::new(SharedString::from(format!("{key}-text")), text)
        .name("Repair text")
        .handle(&handle)
        .mono()
        .fill()
        .on_change(kit::on_edit(cx, |root, words: &str| {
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
            root.app.world_page.save_repair(campaign, None);
        }))
        .on_discard(act(cx, |root, campaign, _, _, _| {
            root.app.world_page.reload_repair(campaign, None);
        }));
    let go = line.map(|number| {
        let label = format!("Go to line {number}");
        kit::button::line([kit::Button::quiet("world-repair-line", label).on_click(
            move |_, window, cx| {
                let words = handle.words(cx);
                let lines = words.split_inclusive('\n').take(number.saturating_sub(1));
                handle.set_caret(lines.map(str::len).sum(), cx);
                handle.focus(window, cx);
            },
        )])
    });
    let controls = kit::v_flex()
        .relative()
        .child(kit::results::keep_tools_clear())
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
    kit::Pane::new("world-repair")
        .fixed()
        .child(
            form.size_full()
                .gap(theme::S)
                .child(kit::scroll::scroll_column("world-repair-heading", head.pl(theme::S)).fit())
                .child(editor)
                .child(kit::scroll::scroll_column("world-repair-actions", controls).fit()),
        )
        .note_column()
        .into_any_element()
}
