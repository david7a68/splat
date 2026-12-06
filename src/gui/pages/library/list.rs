//! The Library's list: the scope drop-down, the sections column, the search and the entry rows
//! (a virtual list: only the rows in view draw), and the empty campaign scope.
use super::{footer, forms};
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{Density, L, S, SCROLL_BAR_WIDTH, Type, TypeExt, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::library::model::{EmptyList, ListMove, ListView};
use crate::lookup::ContentIndex;
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, ScrollStrategy,
    SharedString, Styled, Window, div, prelude::*, px,
};
use std::sync::Arc;

/// The scope drop-down (`Library::scope_menu`): what the catalogue shows. Choosing here never
/// changes the active campaign.
fn scope_menu(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let (choices, chosen, group) = root.app.library.scope_choices(&root.app.campaigns);
    let scopes: Vec<_> = choices.iter().map(|(scope, _)| *scope).collect();
    // Each choice is its scope (a package's id), so two packages of one name stay two.
    kit::Dropdown::keyed(
        "library-scope",
        "What the Library shows",
        choices
            .into_iter()
            .map(|(scope, words)| (format!("{scope:?}"), words)),
        Some(chosen),
    )
    .group_at(group)
    .on_select(cx.listener(move |root, at: &usize, _, cx| {
        if let Some(scope) = scopes.get(*at) {
            root.app.library.choose_scope(*scope);
            cx.notify();
        }
    }))
}

/// A section row: its label, and its count at the right.
fn section_row(
    id: ElementId,
    label: &'static str,
    count: Option<usize>,
    selected: bool,
) -> kit::Row {
    let c = colors();
    kit::Row::new(id, label)
        .height(Density::Read.row())
        .selected(selected)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .ty(if selected { Type::Strong } else { Type::Body })
                .text_color(if selected { c.text } else { c.muted })
                .truncate()
                .child(label),
        )
        .children(count.map(|count| {
            // Named by its words, so a test finds the grouped count.
            let words = crate::design::count(count, "", "");
            kit::target(
                kit::text(Type::Small, c.muted, words.clone()).flex_none(),
                words,
            )
        }))
}

/// The package's About row.
fn about_row(
    label: String,
    selected: bool,
    unsaved: bool,
    (press, listed): (
        impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
        kit::Listed,
    ),
) -> kit::Row {
    let c = colors();
    // The mark has the fault's tone (`about_label`): an unreadable manifest is an error, a
    // deleted one or another problem a warning, as on an entry row.
    let (mark, words) = [
        (icons::ERROR, c.result.error),
        (icons::WARN, c.result.warning),
    ]
    .into_iter()
    .find_map(|(icon, tone)| {
        label
            .strip_prefix(icon)
            .map(|rest| (Some((icon, tone)), rest.trim_start().to_owned()))
    })
    .unwrap_or((None, label.clone()));
    let ty = if selected { Type::Strong } else { Type::Body };
    kit::Row::new("library-about", label.clone())
        .height(Density::Read.row())
        .selected(selected)
        .unsaved(unsaved)
        .children(mark.map(|(icon, tone)| kit::icon(icon, ty, tone).mr(XS)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .ty(ty)
                .text_color(if selected { c.text } else { c.muted })
                .truncate()
                .child(words),
        )
        .listed(listed)
        .on_click(press)
}

/// The sections column of a wide page.
pub(super) fn sections_column(
    root: &mut SplatRoot,
    list: &ListView,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let sections = sections_list(root, list, true, window, cx);
    div()
        .flex()
        .flex_col()
        .size_full()
        .gap(XS)
        .child(div().pr(SCROLL_BAR_WIDTH).child(scope_menu(root, cx)))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(kit::scroll_column("library-sections", sections)),
        )
        .into_any_element()
}

/// What a row of the sections list opens.
#[derive(Clone, Copy)]
enum SectionStop {
    About(crate::library::NoteAt),
    Section(
        crate::library::model::Section,
        Option<crate::library::model::Section>,
    ),
}

/// The package's About row, then (`groups`: a wide page) the sections by group, as one key list
/// (`kit::Keys`): Up and Down move over the rows (a group's heading is no stop), Enter opens
/// the row as a press does. A section has no command of its own, so its row opens no menu.
fn sections_list(
    root: &mut SplatRoot,
    list: &ListView,
    groups: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    // The rows' ids and what each opens: a few dozen sections (exempt from the scale rules).
    let mut stops: Vec<Option<(SharedString, SectionStop)>> = Vec::new();
    let mut open = None;
    if let Some((note, _, selected)) = &list.about {
        if *selected {
            open = Some(SharedString::from("about"));
        }
        stops.push(Some(("about".into(), SectionStop::About(*note))));
    }
    if groups {
        for group in &list.groups {
            if !group.title.is_empty() {
                stops.push(None);
            }
            for row in &group.rows {
                let id = SharedString::from(format!("{:?}/{:?}", row.section, row.kind));
                if row.selected {
                    open = Some(id.clone());
                }
                stops.push(Some((id, SectionStop::Section(row.section, row.kind))));
            }
        }
    }
    let index = std::rc::Rc::new(kit::RowIndex::new(
        stops
            .iter()
            .map(|stop| stop.as_ref().map(|(id, _)| id.clone())),
    ));
    let stops = std::rc::Rc::new(stops);
    let acted = std::rc::Rc::clone(&stops);
    let keys = kit::Keys::new(
        stops.len(),
        stops.len(),
        |root: &mut SplatRoot| &mut root.pages.library.sections,
        move |root: &mut SplatRoot, row, _, cx| {
            match acted
                .get(row)
                .and_then(|stop| stop.as_ref().map(|(_, stop)| *stop))
            {
                Some(SectionStop::About(note)) => root.app.library.open_about(note),
                Some(SectionStop::Section(section, kind)) => {
                    root.app.library.choose_section(section, kind);
                }
                None => return,
            }
            cx.notify();
        },
    )
    .start_at(open)
    .rows(move |_| std::rc::Rc::clone(&index), |_, _| Vec::new());
    let press = |at: usize| {
        let keys = keys.clone();
        cx.listener(move |root, _: &gpui::ClickEvent, window, cx| {
            keys.act(root, at, window, cx);
        })
    };
    let mut rows = Vec::new();
    if let Some((note, label, selected)) = &list.about {
        let at = rows.len();
        rows.push(
            about_row(
                label.clone(),
                *selected,
                root.app.library.note_unsaved(*note),
                (press(at), keys.listed()),
            )
            .into_any_element(),
        );
    }
    if groups {
        for (group_at, group) in list.groups.iter().enumerate() {
            if !group.title.is_empty() {
                rows.push(
                    kit::heading(
                        kit::Heading::Group {
                            title: group.title,
                            count: group.count,
                        },
                        false,
                    )
                    .into_any_element(),
                );
            }
            for (row_at, row) in group.rows.iter().enumerate() {
                let at = rows.len();
                rows.push(
                    section_row(
                        ElementId::Name(format!("library-section-{group_at}-{row_at}").into()),
                        row.label,
                        row.painted.then_some(row.count),
                        row.selected,
                    )
                    .listed(keys.listed())
                    .on_click(press(at))
                    .into_any_element(),
                );
            }
        }
    }
    let name = if groups { "Sections" } else { "About" };
    keys.column("library-sections-keys", name, root, rows, window, cx)
}

/// A row's second line: a leading warning mark in its tone, then the words.
fn subtitle(words: &str) -> impl IntoElement {
    let c = colors();
    let (mark, rest) = match words.strip_prefix(icons::WARN) {
        Some(rest) => (true, rest.trim_start()),
        None => (false, words),
    };
    let (head, folder) = folder_last(rest);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(XS)
        .min_w_0()
        .when(mark, |line| {
            line.child(kit::icon(icons::WARN, Type::Small, c.result.warning))
        })
        .child(
            div()
                .flex()
                .flex_row()
                .min_w_0()
                .ty(Type::Small)
                .text_color(c.muted)
                .child(div().min_w_0().truncate().child(head.to_owned()))
                .children(folder.map(|folder| {
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .child(folder.to_owned())
                })),
        )
}

/// A row's second line split before the folder that ends it (`Same entry in two files · … ·
/// ashen-marches-copy/`): the folder tells two files apart, so the words before it shorten and
/// the folder stays whole (round 25 FF5). No folder: the whole line.
pub(super) fn folder_last(words: &str) -> (&str, Option<&str>) {
    match words.rfind(" · ") {
        Some(at) if words.ends_with('/') => (&words[..at], Some(&words[at..])),
        _ => (words, None),
    }
}

/// The entries column: a compact page's drop-downs, the search, the heading and the rows.
pub(super) fn entries_column(
    root: &mut SplatRoot,
    list: &ListView,
    index: &Option<Arc<ContentIndex>>,
    compact: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let mut column = div().flex().flex_col().size_full();
    if compact {
        let sections: Vec<_> = list.section_choices.iter().map(|(s, _)| *s).collect();
        let chosen = list
            .chosen_section
            .and_then(|chosen| sections.iter().position(|s| *s == chosen));
        let labels = list
            .section_choices
            .iter()
            .map(|(section, label)| match section {
                crate::library::model::Section::All => "All",
                crate::library::model::Section::Characters => "Characters",
                _ => label,
            });
        column = column.child(
            div()
                .flex()
                .flex_row()
                .gap(S)
                .pb(XS)
                .child(div().flex_1().min_w_0().child(scope_menu(root, cx)))
                .when(!sections.is_empty(), |line| {
                    line.child(
                        div().flex_1().min_w_0().child(
                            // While a search lists the whole scope or About is open, no section
                            // is chosen: the control says `Section`, faint.
                            kit::Dropdown::new("library-section", "Section", labels, chosen)
                                .placeholder("Section")
                                .on_select(cx.listener(move |root, at: &usize, _, cx| {
                                    if let Some(section) = sections.get(*at) {
                                        root.app.library.choose_section(*section, None);
                                        cx.notify();
                                    }
                                })),
                        ),
                    )
                }),
        );
    }
    let search = root.app.library.search_text().to_owned();
    let keys = entry_keys(root, list);
    column = column.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(S)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    // Escape clears the words first; with none, it goes on to the page.
                    .capture_key_down(cx.listener(|root, event: &gpui::KeyDownEvent, _, cx| {
                        let escape = event.keystroke.key == "escape"
                            && !event.keystroke.modifiers.modified()
                            && !root.app.library.search_text().is_empty();
                        if escape {
                            root.app.library.set_search("");
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
                    // Down, Up, Page Down and Page Up move the list's active row, as in every
                    // key list (`kit::Keys`); Enter opens it.
                    .child(
                        keys.field(
                            kit::TextField::new("library-search", search.clone())
                                .search()
                                .placeholder("Search by name or detail…")
                                .name("Search the Library")
                                .on_change(cx.listener(|root, words: &str, _, cx| {
                                    root.app.library.set_search(words);
                                    cx.notify();
                                })),
                            cx,
                        ),
                    ),
            )
            .when(!search.is_empty(), |line| {
                line.child(
                    kit::Button::quiet("library-search-clear", "Clear").on_click(cx.listener(
                        |root, _, _, cx| {
                            root.app.library.set_search("");
                            cx.notify();
                        },
                    )),
                )
            }),
    );
    if compact && list.about.is_some() {
        column = column.child(sections_list(root, list, false, window, cx));
    }
    if let Some((facts, entries)) = list.filter_bar {
        let library = &root.app.library;
        column = column.child(
            div().pt(XS).child(
                kit::FilterBar::new(
                    "library-filter",
                    &library.filter(),
                    || library.filter_choices(),
                    window,
                    cx,
                )
                .facts(facts)
                .entries(entries)
                .on_change(cx.listener(
                    |root, filter: &splat_content::content::creature_filter::Filter, _, cx| {
                        root.app.library.set_filter(filter.clone());
                        cx.notify();
                    },
                )),
            ),
        );
    }
    match list.heading {
        Some((title, count)) => {
            column = column.child(kit::heading(kit::Heading::Group { title, count }, false));
        }
        None => column = column.child(kit::gap(XS)),
    }
    if list.close_names {
        column = column.child(kit::text(
            Type::Body,
            c.muted,
            crate::library::model::CLOSE_NAMES,
        ));
    }
    if let Some(empty) = &list.empty {
        if list.heading.is_none() {
            column = column.child(kit::gap(S));
        }
        column = column.child(match empty {
            EmptyList::Package { name, form: true } => div()
                .flex()
                .flex_col()
                .gap(S)
                .child(kit::icon(icons::LIBRARY, Type::Title, c.muted))
                .child(kit::text(
                    Type::Title,
                    c.text,
                    format!("No entries in {name} yet"),
                ))
                .into_any_element(),
            EmptyList::Package { name, form: false } => kit::empty_state(
                icons::LIBRARY,
                format!("No entries in {name} yet"),
                "Create the first entry.",
                Some(
                    kit::Button::secondary("library-empty-new", "New entry")
                        .icon(icons::ADD)
                        .on_click(cx.listener(|root, _, _, cx| {
                            root.app.library.start_package_entry();
                            cx.notify();
                        })),
                ),
            )
            .into_any_element(),
            EmptyList::Words { words, wider } => div()
                .flex()
                .flex_col()
                .items_start()
                .pl(S)
                .child(kit::text(Type::Body, c.muted, words.clone()))
                .when(*wider, |block| {
                    block.child(
                        kit::Button::quiet(
                            "library-search-everything",
                            crate::library::SEARCH_EVERYTHING,
                        )
                        .density(Density::Read)
                        .line_start()
                        .on_click(cx.listener(|root, _, _, cx| {
                            root.app.library.search_everything();
                            cx.notify();
                        })),
                    )
                })
                .into_any_element(),
        });
    }
    let handle = root.pages.library.keys.scroll().clone();
    // The list's place in the window, for its view and by the file at its top; then the page's
    // own move.
    // Back or Forward: the place the trail kept with the entry comes back first.
    if let Some(place) = root.app.library.take_restore_list() {
        root.pages.lists.restore(place);
    }
    let library = &root.app.library;
    let key = kit::PlaceKey::new("library-entries", root.app.campaigns.active_id())
        .view(&library.list_query());
    root.pages.lists.keep(&key, &handle, list.rows, |row| {
        library.row_file(row).map(|file| kit::RowKey::of(&file))
    });
    let place = root.pages.lists.place(&key);
    root.app.library.set_list_place(place);
    match (list.list_move, list.selected_row) {
        (Some(ListMove::Reveal), Some(row)) => handle.scroll_to_item(row, ScrollStrategy::Center),
        // Back or Forward: the list at its kept place, and the open row in view.
        (Some(ListMove::Restore), Some(row)) => {
            handle.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        _ => {}
    }
    root.pages.library.list_rows = list.rows;
    let index = index.clone();
    let row_keys = keys.clone();
    let rows = keys.fill(
        "library-entries",
        "Entries",
        root,
        cx.processor(
            move |root: &mut SplatRoot, range: std::ops::Range<usize>, _, cx| {
                let unsaved = root.app.library.unsaved_entry();
                range
                    .filter_map(|row| {
                        let entry = root.app.library.entry_row(row, index.as_deref())?;
                        let id = entry.id;
                        let c = colors();
                        let name: SharedString = entry.name.clone().into();
                        let press = row_keys.clone();
                        // A drag of the row carries its entry (`kit::drag::Entry`: folder, file,
                        // id): into a note as its link, into an encounter as a creature.
                        let drag = entry.entry.clone().map(|file| {
                            (file, kit::drag::Ghost::new(icons::LIBRARY, name.clone()))
                        });
                        Some(
                            div()
                                .id(ElementId::Name(format!("library-entry-{id}").into()))
                                .w_full()
                                .with_tooltip(entry.hover.clone())
                                .child(
                                    kit::Row::new(
                                        ElementId::Name(format!("library-row-{id}").into()),
                                        format!("{} · {}", entry.name, entry.subtitle),
                                    )
                                    .listed(press.listed())
                                    .height(px(crate::design::ENTRY_ROW_HEIGHT))
                                    .selected(entry.selected)
                                    .unsaved(unsaved == Some(entry.id))
                                    .drags(drag)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .ty(if entry.selected {
                                                        Type::Strong
                                                    } else {
                                                        Type::Body
                                                    })
                                                    .text_color(c.text)
                                                    .truncate()
                                                    .child(name),
                                            )
                                            .child(subtitle(&entry.subtitle)),
                                    )
                                    .on_click(cx.listener(
                                        move |root, _, window, cx| {
                                            press.act(root, row, window, cx);
                                        },
                                    )),
                                ),
                        )
                    })
                    .collect::<Vec<_>>()
            },
        ),
        cx,
    );
    root.pages.library.entry_keys = Some(keys);
    column
        .child(div().flex_1().min_h_0().pt(XS).child(rows))
        .into_any_element()
}

/// The Library list's rows by their notes, as the key list reads them (`Library::list_rows`).
struct EntryIds(Option<crate::library::model::ListRows>);

impl kit::RowIds for EntryIds {
    fn id(&self, row: usize) -> Option<SharedString> {
        self.0.as_ref()?.id(row).map(SharedString::from)
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        self.0.as_ref()?.row_of(id)
    }
}

/// The entry list's keys (`kit::Keys`): Up, Down, Page Up, Page Down, Home and End move the
/// active row, Enter or Space opens it as a press does (a draft keeps it: it opens beside, in
/// Lookup). A row copies its `[[link]]` on Ctrl+C and opens in Lookup on Ctrl+click or a middle
/// click; its menu (Shift+F10, right-click) lists both (`entry_commands`).
fn entry_keys(root: &mut SplatRoot, list: &ListView) -> kit::Keys<SplatRoot> {
    // A new list (other words, scope, section or filter) starts with no active row, as a
    // search starts at its first result; a change to the notes keeps it on its note.
    let query = root.app.library.list_query().cloned();
    let library = &mut root.pages.library;
    if library.entry_query != query {
        library.keys.reset();
        library.entry_query = query;
    }
    let open = list
        .selected_row
        .and_then(|row| root.app.library.list_rows()?.id(row));
    kit::Keys::new(
        list.rows,
        10,
        |root: &mut SplatRoot| &mut root.pages.library.keys,
        |root: &mut SplatRoot, row, _, cx| {
            if let Some(entry) = root.app.library.entry_row(row, None) {
                root.app.library.press_entry(entry.note);
                cx.notify();
            }
        },
    )
    .start_at(open)
    .rows(
        |root: &mut SplatRoot| std::rc::Rc::new(EntryIds(root.app.library.list_rows())),
        entry_commands,
    )
}

/// What an entry's row does from its keys and its menu: the one list of its commands, so a new
/// command is one more item here.
fn entry_commands(root: &mut SplatRoot, id: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    let Some((_, Some(file))) = root.app.library.listed_note(id) else {
        return Vec::new();
    };
    // The row's own file in the link index, by the one resolver a drag of the row uses: two
    // files can hold one id (a sync conflict's copy, two packages), and each row acts on its
    // own. A file the index does not hold, or no link can name alone, has no Copy link.
    let Some(index) = super::link_index(root) else {
        return Vec::new();
    };
    let Ok(position) = index.at_entry_file(&file) else {
        return Vec::new();
    };
    let Ok(link) = crate::gui::links::written_link(
        &index,
        position,
        None,
        splat_content_ui::note_editor::LinkContext::Prose,
    ) else {
        return Vec::new();
    };
    let link = link.text().to_owned();
    let entry = &index.items[position].entry;
    let to = crate::lookup::card::Destination::Object {
        id: entry.id,
        path: entry.path.clone(),
        heading: None,
    };
    vec![
        kit::RowCommand::keyed(
            kit::RowAction::CopyLink,
            "Copy link",
            move |_: &mut SplatRoot, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(link.clone()));
            },
        ),
        kit::RowCommand::keyed(
            kit::RowAction::Beside,
            "Open in Lookup",
            move |root: &mut SplatRoot, _, cx| {
                root.app.open_destination_in_lookup(&to);
                cx.notify();
            },
        ),
    ]
}

/// The campaign scope with no entries of its own: the scope drop-down, then a pane with the New
/// entry form or the empty state, and the page's footer.
pub(super) fn empty_scope(
    root: &mut SplatRoot,
    _width: f32,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let (_, new_form) = root.app.library.forms();
    let body =
        if new_form {
            forms::new_entry(root, window, cx)
        } else {
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(S)
                .child(kit::icon(icons::LIBRARY, Type::Title, c.muted))
                .child(kit::text(Type::Title, c.text, "No entries of your own yet"))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .child(kit::text(Type::Body, c.muted, "Copy an "))
                        .child(kit::link("library-can-use", "entry you can use").on_click(
                            cx.listener(|root, _, _, cx| {
                                root.app.library.show_usable();
                                cx.notify();
                            }),
                        ))
                        .child(kit::text(Type::Body, c.muted, ", or make a new one here.")),
                )
                .child(
                    kit::Button::primary("library-empty-scope-new", "New entry")
                        .icon(icons::ADD)
                        .on_click(cx.listener(|root, _, _, cx| {
                            root.app.library.start_entry();
                            cx.notify();
                        })),
                )
                .into_any_element()
        };
    let lines = root.app.library.form_footer(&root.app.campaigns);
    let scope = kit::UndoScope::new("library-empty-scope");
    let mut pane = kit::Pane::new("library-empty-scope")
        .scope(&scope)
        .child(body);
    for line in footer::render(&scope, lines, cx) {
        pane = pane.footer(line);
    }
    div()
        .flex()
        .flex_col()
        .size_full()
        .gap(L)
        .child(div().w(px(166.0)).child(scope_menu(root, cx)))
        .child(div().flex_1().min_h_0().child(pane))
        .into_any_element()
}
