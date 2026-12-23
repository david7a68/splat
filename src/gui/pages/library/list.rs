//! The list of the Library: the scope, the sections, the search with its filter, and the rows.
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{Density, S, SCROLL_BAR_WIDTH, Type, TypeExt, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::library::{Form, Reveal, Rows, Scope, Section, scope_name};
use crate::lookup::{ContentIndex, EntryFile};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, ScrollStrategy, SharedString,
    Styled, Window, div, prelude::*, px,
};
use splat_content::content::creature_filter::Filter;
use std::{rc::Rc, sync::Arc};

pub(super) const SEARCH_HINT: &str = "Search name or text…";

fn scope_menu(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> impl IntoElement + use<> {
    let campaigns = &root.app.campaigns;
    let (choices, group) = root.app.library.scope_choices(campaigns);
    let scope = root.app.library.view.scope;
    // Without a campaign, "Available here" is every source.
    let known = choices.iter().any(|(choice, _)| *choice == scope);
    let chosen = Some(if known { scope } else { Scope::All });
    kit::Dropdown::keyed("library-scope", "What the Library shows", choices, chosen)
        .group_at(group)
        .trigger_label(Scope::Uses, scope_name(campaigns, Scope::Uses))
        .trigger_label(Scope::Campaign, scope_name(campaigns, Scope::Campaign))
        .one_line()
        .on_select(kit::on_edit(cx, |root, scope: &Scope| {
            root.app.library.choose_scope(*scope)
        }))
}

/// A row of the sections. `mark` goes before its words.
fn section_row(
    id: impl Into<ElementId>,
    label: SharedString,
    count: Option<usize>,
    selected: bool,
    mark: Option<(&'static str, gpui::Hsla)>,
) -> kit::Row {
    let c = colors();
    let count = count.map(|count| crate::design::count(count, "", ""));
    let ty = if selected { Type::Strong } else { Type::Body };
    let name = match (&count, mark) {
        (Some(count), _) if label == Section::All.label() => format!("{label} {count}").into(),
        (_, Some((icon, _))) => format!("{icon} {label}").into(),
        _ => label.clone(),
    };
    kit::Row::new(id.into(), name)
        .height(Density::Read.row())
        .selected(selected)
        .children(mark.map(|(icon, tone)| kit::icon(icon, ty, tone).mr(XS)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .ty(ty)
                .text_color(if selected { c.text } else { c.muted })
                .truncate()
                .child(label.clone()),
        )
        .children(
            count
                .filter(|_| label != Section::All.label())
                .map(|count| {
                    kit::target(
                        kit::secondary_text(count.clone()).flex_none(),
                        count.clone(),
                    )
                }),
        )
}

fn browse_controls(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> impl IntoElement + use<> {
    let library = &root.app.library;
    let sections: Vec<_> = Section::GROUPS
        .iter()
        .flat_map(|(_, sections)| sections.iter().copied())
        .filter(|section| library.count(*section) > 0)
        .map(|section| (section, section.label().to_owned()))
        .collect();
    let chosen = (!library.about_open()).then_some(library.view.section);
    let part = || div().flex_1().min_w(px(136.0));
    kit::flex_row()
        .flex_wrap()
        .gap_x(S)
        .gap_y(XS)
        .pb(XS)
        .child(part().child(scope_menu(root, cx)))
        .when(!sections.is_empty(), |line| {
            line.child(
                part().child(
                    kit::Dropdown::keyed("library-section", "Section", sections, chosen)
                        .placeholder("Section")
                        .on_select(kit::on_edit(cx, |root, section: &Section| {
                            root.app.library.choose_section(*section);
                        })),
                ),
            )
        })
}

pub(super) fn sections_column(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let sections = sections_list(root, true, window, cx);
    let column = kit::scroll_column("library-sections", sections);
    kit::v_flex()
        .size_full()
        .gap(XS)
        .child(div().pr(SCROLL_BAR_WIDTH).child(scope_menu(root, cx)))
        .child(div().flex_1().min_h_0().child(column))
        .into_any_element()
}

/// The sections that hold entries, and the package details as the row without a section.
fn sections_list(
    root: &mut SplatRoot,
    groups: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    type Stop = (SharedString, Option<Section>);
    let library = &root.app.library;
    let about_open = library.about_open();
    let mut rows: Vec<(Option<Stop>, bool, AnyRow)> = Vec::new();
    enum AnyRow {
        Row(Box<kit::Row>),
        Heading(AnyElement),
    }
    if let (Some(at), Some(loaded)) = (library.about(), &library.loaded) {
        let (note, c) = (&loaded.notes[at], colors().result);
        let mark = match &note.error {
            Some(_) if !note.manifest_gone => Some((icons::ERROR, c.error)),
            None if !loaded.has_problem(at) => None,
            _ => Some((icons::WARN, c.warning)),
        };
        let label = format!("About {}", note.owner.source());
        let unsaved = library.dirty() && library.selected() == Some(at);
        let row = section_row("library-about", label.into(), None, about_open, mark);
        let row = AnyRow::Row(row.unsaved(unsaved).into());
        rows.push((Some(("about".into(), None)), about_open, row));
    }
    for (group_at, (title, sections)) in Section::GROUPS.iter().enumerate().filter(|_| groups) {
        let listed = sections
            .iter()
            .map(|&section| (section, library.count(section)));
        let listed: Vec<_> = listed.filter(|(_, count)| *count > 0).collect();
        if listed.is_empty() {
            continue;
        }
        if !title.is_empty() {
            let count = listed.iter().map(|(_, count)| count).sum();
            let heading = kit::group_heading(title, count, false).into_any_element();
            rows.push((None, false, AnyRow::Heading(heading)));
        }
        let alone = listed.len() == 1 && !title.is_empty();
        for (row_at, (section, count)) in listed.into_iter().enumerate() {
            let selected = !about_open && library.view.section == section;
            let id = ElementId::Name(format!("library-section-{group_at}-{row_at}").into());
            let count = (!alone).then_some(count);
            let row = section_row(id, section.label().into(), count, selected, None);
            let stop = (format!("{section:?}").into(), Some(section));
            rows.push((Some(stop), selected, AnyRow::Row(row.into())));
        }
    }
    let ids = rows
        .iter()
        .map(|(stop, ..)| stop.as_ref().map(|(id, _)| id.clone()));
    let index = Rc::new(kit::RowIndex::new(ids));
    let open = rows.iter().find(|(_, selected, _)| *selected);
    let open = open.and_then(|(stop, ..)| Some(stop.as_ref()?.0.clone()));
    let stops: Vec<Option<Option<Section>>> = rows
        .iter()
        .map(|(stop, ..)| stop.as_ref().map(|(_, stop)| *stop))
        .collect();
    let keys = kit::Keys::new(
        stops.len(),
        stops.len(),
        |root: &mut SplatRoot| &mut root.pages.library.sections,
        move |root: &mut SplatRoot, row, _, cx| {
            match stops.get(row) {
                Some(Some(None)) => root.app.library.open_about(),
                Some(Some(Some(section))) => root.app.library.choose_section(*section),
                _ => return,
            }
            cx.notify();
        },
    )
    .start_at(open)
    .indexed(move |_| Rc::clone(&index));
    let rows = rows
        .into_iter()
        .enumerate()
        .map(|(at, (.., row))| match row {
            AnyRow::Row(row) => row.bind(&keys, at, cx.weak_entity()).into_any_element(),
            AnyRow::Heading(heading) => heading,
        });
    let rows = rows.collect();
    let name = if groups { "Sections" } else { "About" };
    keys.column("library-sections-keys", name, root, rows, window, cx)
}

/// The words of a row. Its folder comes last and is never cut.
fn subtitle(words: &str) -> impl IntoElement {
    kit::list::detail(words, |rest, color| {
        let (head, folder) = folder_last(rest);
        kit::flex_row()
            .min_w_0()
            .ty(Type::Small)
            .text_color(color)
            .child(div().min_w_0().truncate().child(head.to_owned()))
            .children(folder.map(|folder| {
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .child(folder.to_owned())
            }))
    })
}

pub(super) fn folder_last(words: &str) -> (&str, Option<&str>) {
    match words.rfind(" · ") {
        Some(at) if words.ends_with('/') => (&words[..at], Some(&words[at..])),
        _ => (words, None),
    }
}

fn search_field(
    root: &SplatRoot,
    keys: &kit::Keys<SplatRoot>,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement + use<> {
    let field = kit::TextField::search_for(
        "library-search",
        root.app.library.view.search.clone(),
        "Search the Library",
        SEARCH_HINT,
        cx,
        |root, words| {
            root.pages.library.find_after_open = None;
            root.app.library.set_search(words);
        },
    )
    .tight()
    .clearable("library-search-clear", "Clear");
    let find = cx.listener(|root, _: &kit::find::Find, window, cx| {
        let asked = root.pages.library.find_after_open.take();
        if asked.is_some() && asked == super::reading(root) && !root.modal_open(window, cx) {
            root.pages.library.find.open(window, cx);
            cx.notify();
        } else {
            cx.propagate();
        }
    });
    keys.field(field, cx).on_action(find)
}

fn empty_list(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let library = &root.app.library;
    let scope = library.view.scope;
    if library.total() == 0 && !library.view.searching() && scope != Scope::Uses {
        let title = match scope {
            Scope::Package(id) => {
                let package = root.app.campaigns.registered_module(id);
                let name = package.map_or("this package", |package| &package.name);
                format!("No entries in {name} yet")
            }
            _ => "No entries of your own yet".to_owned(),
        };
        if library.form == Form::Entry {
            return kit::empty::beside_form(icons::LIBRARY, title).into_any_element();
        }
        let new = kit::Button::primary("library-empty-new", "New entry")
            .opens_form()
            .icon(icons::ADD)
            .on_click(kit::clicked(cx, |root| root.app.library.open_new_entry()));
        let help = "Create the first entry, or copy one from another source.";
        return kit::empty_state(icons::LIBRARY, title, help, Some(new)).into_any_element();
    }
    let words = library.empty_words(&root.app.campaigns);
    kit::v_flex()
        .items_start()
        .pl(S)
        .child(kit::text(Type::Body, colors().muted, words))
        .children(hidden(root, cx))
        .into_any_element()
}

fn hidden(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<kit::Link> {
    let words = root.app.library.hidden_words()?;
    let show = kit::Link::new("library-show-hidden", words).hint("Show them, with the same words");
    Some(show.on_click(kit::clicked(cx, |root| root.app.library.show_hidden())))
}

pub(super) fn entries_column(
    root: &mut SplatRoot,
    index: Option<&Arc<ContentIndex>>,
    compact: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let count = root.app.library.found().map_or(0, |found| found.len());
    let keys = entry_keys(root, count);
    let mut column = kit::v_flex()
        .size_full()
        .when(compact, |column| column.child(browse_controls(root, cx)))
        .child(search_field(root, &keys, cx));
    if compact && root.app.library.about().is_some() {
        column = column.child(sections_list(root, false, window, cx));
    }
    let library = &root.app.library;
    let (view, filter) = (&library.view, library.view.filter());
    let searching = library.searching_bodies();
    let title = match view.section {
        _ if view.searching() => Some("Results"),
        _ if !filter.is_empty() => Some("Matches"),
        Section::All => None,
        section => compact.then(|| section.label()),
    };
    let mut heading = kit::wrapping_row().gap_x(S).gap_y(XS).pt(XS);
    if let Some((facts, entries)) = view.facts() {
        let help = "Counts include all entries in the selected sources.";
        let bar = kit::FilterBar::new(
            "library-filter",
            &filter,
            || library.filter_choices(),
            window,
            cx,
        );
        let bar = bar
            .search_actions(kit::secondary_text(help), 0)
            .facts(facts)
            .entries(entries)
            .on_change(kit::on_edit(cx, |root, filter: &Filter| {
                root.app.library.set_filter(filter.clone());
            }));
        heading = heading.child(div().min_w_0().child(bar));
    }
    if searching {
        heading = heading.child(kit::searching());
    } else if let Some(title) = title {
        heading = heading
            .child(kit::text::group_label(title, count).flex_none())
            .children(hidden(root, cx).filter(|_| count > 0).map(kit::Link::small));
    }
    column = column
        .children(
            library
                .outside()
                .map(|name| kit::secondary_text(format!("“{name}” is outside these results."))),
        )
        .child(heading)
        .children(
            library
                .close_names()
                .map(|words| kit::text(Type::Body, colors().muted, words)),
        );
    if count == 0 && !searching {
        column = column
            .when(title.is_none(), |column| column.child(kit::gap(S)))
            .child(empty_list(root, cx));
    }
    let handle = root.pages.library.keys.scroll().clone();
    let reveal = root.app.library.take_reveal();
    if let Some(Reveal::Place(Some(place))) = &reveal {
        root.pages.lists.restore(*place);
    }
    let library = &root.app.library;
    let key = kit::PlaceKey::new("library-entries", root.app.campaigns.active_id())
        .view(&library.query());
    root.pages.lists.keep(&key, &handle, count, |row| {
        let note = library.found()?.note(row)?;
        Some(kit::RowKey::of(
            &library.loaded.as_ref()?.notes[note].file(),
        ))
    });
    let selected = library.selected_row();
    let place = root.pages.lists.place(&key);
    root.app.library.set_list_place(place);
    if let Some((reveal, row)) = reveal.zip(selected) {
        let how = match reveal {
            Reveal::Row => ScrollStrategy::Center,
            Reveal::Place(_) => ScrollStrategy::Nearest,
        };
        handle.scroll_to_item(row, how);
    }
    let index = index.cloned();
    let row_keys = keys.clone();
    let rows = kit::virtual_list::visible_rows(cx, move |root, row, _, cx| {
        let library = &root.app.library;
        let entry = library.entry_row(row, index.as_deref())?;
        let (at, open) = (entry.at, library.selected() == Some(entry.at));
        let name: SharedString = entry.name.into();
        let ghost = |file| (file, kit::drag::Ghost::new(icons::LIBRARY, name.clone()));
        let id = |part| ElementId::Name(format!("library-{part}-{at}").into());
        let words = format!("{name} · {}", entry.subtitle);
        let line = kit::Row::new(id("row"), words)
            .bind(&row_keys, row, cx.weak_entity())
            .height(px(crate::design::ENTRY_ROW_HEIGHT))
            .selected(open)
            .unsaved(open && library.dirty())
            .drags(entry.file.map(ghost))
            .child(kit::list::two_lines(
                kit::list::title(name.clone(), open, &[]),
                subtitle(&entry.subtitle),
            ));
        Some(
            div()
                .id(id("entry"))
                .w_full()
                .with_tooltip(entry.hover)
                .child(line),
        )
    });
    let rows = keys.fill("library-entries", "Entries", root, rows, cx);
    root.pages.library.entry_keys = Some(keys);
    column
        .child(div().flex_1().min_h_0().pt(XS).child(rows))
        .into_any_element()
}

struct EntryIds(Option<Rows>);

impl kit::RowIds for EntryIds {
    fn id(&self, row: usize) -> Option<SharedString> {
        self.0.as_ref()?.id(row).map(SharedString::from)
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        self.0.as_ref()?.row_of(id)
    }
}

fn entry_keys(root: &mut SplatRoot, count: usize) -> kit::Keys<SplatRoot> {
    let library = &root.app.library;
    let asked = Some((library.query(), library.searching_bodies()));
    let old = std::mem::replace(&mut root.pages.library.query, asked.clone());
    let answered = old != asked;
    let changed = old.map(|old| old.0) != asked.map(|asked| asked.0);
    if changed {
        root.pages.library.keys.reset();
    }
    let lead = library.leading_row().filter(|row| *row < count);
    let keys = kit::Keys::new(
        count,
        10,
        |root: &mut SplatRoot| &mut root.pages.library.keys,
        |root: &mut SplatRoot, row, window, cx| {
            let library = &mut root.app.library;
            let Some(at) = library.found().and_then(|found| found.note(row)) else {
                return;
            };
            library.press(at);
            let pressed = !library.dirty() && !root.pages.library.keys.focused(window);
            root.pages.library.find_after_open = pressed.then(|| super::reading(root)).flatten();
            cx.notify();
        },
    )
    .rows(
        |root: &mut SplatRoot| Rc::new(EntryIds(root.app.library.rows())),
        entry_commands,
    );
    // The leading row is active until the DM moves to another one.
    let active = keys.active(root);
    let leads = active.is_none() || root.pages.library.keys.suggested();
    if changed || leads && (answered || active != lead) {
        keys.suggest(root, lead, answered);
    }
    keys
}

fn entry_commands(root: &mut SplatRoot, id: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    let library = &root.app.library;
    let Some(at) = library.rows().and_then(|rows| rows.note_of(id)) else {
        return Vec::new();
    };
    let file = library.note_file(at);
    let mut commands = file.map_or_else(Vec::new, |file| entry_links(root, id, file));
    if commands.is_empty() {
        commands.push(kit::RowCommand::unavailable_link());
    }
    if library.deletable(at) {
        commands.push(
            kit::RowCommand::keyed(
                kit::RowAction::Delete,
                "Delete entry",
                move |root: &mut SplatRoot, _, cx| {
                    root.app.library.delete_row(at);
                    cx.notify();
                },
            )
            .blocked(library.page_locked()),
        );
    }
    commands
}

fn entry_links(root: &SplatRoot, id: &str, file: EntryFile) -> Vec<kit::RowCommand<SplatRoot>> {
    use splat_content_ui::note_editor::LinkContext::Prose;
    let index = super::link_index(root);
    let link = index.and_then(|index| {
        let at = index.at_entry_file(&file).ok()?;
        let link = crate::gui::links::written_link(&index, at, None, Prose).ok()?;
        Some(link.text().to_owned())
    });
    let Some(link) = link else { return Vec::new() };
    let owner = SharedString::from(id.to_owned());
    vec![
        kit::RowCommand::keyed(
            kit::RowAction::CopyLink,
            "Copy link",
            move |root: &mut SplatRoot, window, cx| {
                let keys = &mut root.pages.library.keys;
                keys.copy_link(owner.clone(), link.clone(), window, cx);
            },
        ),
        kit::RowCommand::keyed(
            kit::RowAction::Beside,
            "Open in Lookup",
            move |root: &mut SplatRoot, _, cx| {
                root.app.open_library_file(&file);
                cx.notify();
            },
        ),
    ]
}
