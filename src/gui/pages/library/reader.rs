//! The Library's reader pane (`Library::editor` and `editor_pane`): a form in its place, the empty
//! reader, or the open entry: its toolbar, its owner and file line, its save row, then Read (the
//! title, the body's notices, the body) or Edit Markdown (the editor), or a changed file's
//! choices and comparison; the pane's footer under it all.
use super::{footer, forms};
use crate::gui::kit::WithTooltip as _;
use crate::gui::pages::reader::entry::{EntryText, EntryView, Source};
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, L, M, READER_MEASURE, S, Type, TypeExt, XS, colors,
};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::library::model::{ReaderAct, ReaderView, ToolbarOwner};
use crate::library::view::NoLinks;
use crate::lookup::ContentIndex;
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::*, px,
};
use std::rc::Rc;
use std::sync::Arc;

/// The width the reader's lines keep (`view::WIDE_READER`).
const EDITOR_MAX_WIDTH: f32 = crate::library::EDITOR_MAX_WIDTH;

pub(super) fn pane(
    root: &mut SplatRoot,
    index: &Option<Arc<ContentIndex>>,
    width: f32,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (package_form, new_form) = root.app.library.forms();
    if package_form || new_form {
        // A form has no reader: the page's results sit in the pane's message footer.
        let body = if package_form {
            forms::package_form(root, window, cx)
        } else {
            forms::new_entry(root, window, cx)
        };
        let lines = root.app.library.form_footer(&root.app.campaigns);
        let scope = footer::reader_scope();
        let mut pane = kit::Pane::new("library-form")
            .flush()
            .scope(&scope)
            .child(body);
        for line in footer::render(&scope, lines, cx) {
            pane = pane.footer(line);
        }
        return pane.into_any_element();
    }
    let subtitle = root.app.library.open_subtitle();
    let view = {
        let app = &mut root.app;
        app.library
            .reader_view(&app.campaigns, index.as_ref(), &subtitle)
    };
    let Some((view, lines)) = view else {
        return empty_reader(root, cx);
    };
    let footer = footer::render(&footer::reader_scope(), lines, cx);
    entry(root, view, width, footer, index, window, cx)
}

/// No entry open: the empty reader, with the page's results in its footer.
fn empty_reader(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let campaigns = &root.app.campaigns;
    let body = if campaigns.active_campaign().is_some() || !campaigns.modules().is_empty() {
        "Choose one from the list, or make a new one."
    } else {
        "Choose one from the list."
    };
    let lines = root.app.library.empty_reader_footer(&root.app.campaigns);
    let scope = footer::reader_scope();
    let mut pane = kit::Pane::new("library-empty-reader")
        .flush()
        .scope(&scope)
        .child(kit::empty_state(
            icons::LIBRARY,
            "No entry open",
            body,
            None::<AnyElement>,
        ));
    for line in footer::render(&scope, lines, cx) {
        pane = pane.footer(line);
    }
    pane.into_any_element()
}

fn more_id(owner: &ToolbarOwner) -> ElementId {
    SharedString::from(format!("library-more-{owner:?}")).into()
}

pub(crate) fn dismiss_more(root: &SplatRoot, window: &mut Window, cx: &mut gpui::App) {
    if root.app.page == crate::Page::Library
        && let Some(owner) = root.app.library.toolbar_owner()
        && kit::menu::is_open(&more_id(&owner), window, cx)
    {
        kit::menu::close_open_popup(window, cx);
    }
}

fn current(root: &SplatRoot, owner: &ToolbarOwner) -> bool {
    root.app.page == crate::Page::Library
        && root.app.library.toolbar_owner().as_ref() == Some(owner)
}

/// Keep Back in the same place when the source label changes.
fn toolbar_mode(
    view: &ReaderView,
    owner: ToolbarOwner,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> (kit::Segmented, gpui::Pixels) {
    let bar = &view.toolbar;
    let mode = kit::Segmented::new(
        "library-mode",
        ["Read", bar.source_label],
        usize::from(bar.source),
    )
    .on_select(kit::on_edit(cx, move |root, at: &usize| {
        if current(root, &owner) {
            root.app.library.set_source(*at == 1);
        }
    }));
    let reserved = mode
        .width(window)
        .max(kit::Segmented::new("library-mode", ["Read", "Markdown source"], 0).width(window));
    (mode, reserved)
}

/// Keep the mode and as many leading actions as fit. Measure the actual
/// column, including any change to a splitter or the panel beside it.
fn toolbar(
    root: &SplatRoot,
    view: &ReaderView,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let bar = &view.toolbar;
    let width = window.use_keyed_state("library-toolbar-width", cx, |_, _| px(0.));
    let mut room = *width.read(cx);
    let owner = root.app.library.toolbar_owner().expect("an open note");
    let more = kit::Button::quiet("library-more", "More").density(Density::Read);
    let reserve = more.width(window) + S;
    let mut items = Vec::new();
    let unsaved = root.app.library.unsaved_entry().is_some();
    if unsaved {
        room -= S + kit::measure::width(window, Type::Body, icons::DRAFT);
    }
    let (mode, reserved) = toolbar_mode(view, owner.clone(), window, cx);
    let mut line = kit::h_flex()
        .relative()
        .w_full()
        .gap(S)
        .min_h(Density::Read.control())
        .child(kit::on_prepaint(move |bounds, window, cx| {
            if *width.read(cx) != bounds.size.width {
                width.update(cx, |width, _| *width = bounds.size.width);
                crate::gui::kit::refresh_next_frame(window);
            }
        }));
    // With Lookup beside a narrow list even the mode may need the menu.
    let back = root
        .places
        .destination(crate::history::Step::Back, &root.app)
        .is_some_and(crate::places::Place::in_library);
    let extras = !bar.actions.is_empty();
    if room < reserved || ((back || extras) && room < reserved + reserve) {
        mode.in_menu(window, cx);
        for (source, label) in [(false, "Read"), (true, bar.source_label)] {
            let owner = owner.clone();
            items.push(
                kit::MenuItem::new(label)
                    .checked(source == bar.source)
                    .blocked(bar.mode_blocked.clone())
                    .on_click(kit::clicked(cx, move |root| {
                        if current(root, &owner) {
                            root.app.library.set_source(source);
                        }
                    })),
            );
        }
        room = px(0.);
    } else {
        let mode = match &bar.mode_blocked {
            Some(reason) => div()
                .id("library-mode-lock")
                .opacity(0.6)
                .with_tooltip(reason.clone())
                .child(mode)
                .into_any_element(),
            None => mode.into_any_element(),
        };
        room -= reserved;
        line = line.child(div().w(reserved).child(mode));
    }
    if back {
        let back = || {
            kit::Button::quiet("library-back", "Back")
                .icon(icons::HISTORY_BACK)
                .density(Density::Read)
                .hint("Return to the entry before this link. During a draft, read it in Lookup.")
        };
        let with_key = back().key("Alt+Left");
        let button = if with_key.width(window) + S + reserve <= room {
            with_key
        } else {
            back()
        };
        let owner = owner.clone();
        let go = cx.listener(move |root, _, window, cx| {
            if current(root, &owner) {
                crate::gui::places::step(root, crate::history::Step::Back, window, cx);
            }
        });
        room -= S + button.width(window);
        let remaining = if extras { reserve } else { px(0.) };
        if room < remaining {
            items.push(kit::MenuItem::new("Back").on_click(go));
        } else {
            line = line.child(button.on_click(go));
        }
    }
    if unsaved {
        line = line.child(kit::unsaved_mark("library-reader-unsaved"));
    }
    let mut used = px(0.);
    let buttons = bar
        .actions
        .iter()
        .enumerate()
        .map(|(at, (label, _, _))| {
            let button =
                kit::Button::quiet(ElementId::Name(format!("library-act-{at}").into()), *label)
                    .density(Density::Read);
            used += S + button.width(window);
            (button, used)
        })
        .collect::<Vec<_>>();
    // Reserve More even on a wide reader. Delete is always last, apart from frequent actions.
    if used > room
        || bar
            .actions
            .iter()
            .any(|(_, act, _)| *act == ReaderAct::Delete)
    {
        room -= reserve;
    }
    for ((button, end), &(label, act, ref blocked)) in buttons.into_iter().zip(&bar.actions) {
        let owner = owner.clone();
        let press = kit::clicked(cx, move |root| {
            if root.app.page == crate::Page::Library {
                let index = super::link_index(root);
                let app = &mut root.app;
                app.library
                    .reader_act(&owner, label, act, &app.campaigns, index.as_ref());
            }
        });
        if act != ReaderAct::Delete && end <= room {
            line = line.child(button.blocked(blocked.clone()).on_click(press));
        } else {
            let item = kit::MenuItem::new(label)
                .blocked(blocked.clone())
                .on_click(press);
            items.push(if act == ReaderAct::Delete {
                item.destructive()
            } else {
                item
            });
        }
    }
    if !items.is_empty() {
        let menu = items.into_iter().fold(
            kit::MenuButton::new(more_id(&owner), more),
            kit::MenuButton::item,
        );
        line = line.child(div().flex_1().min_w_0().flex().justify_end().child(menu));
    }
    kit::v_flex()
        .child(line)
        .children(
            bar.draft_reason
                .iter()
                .chain(&bar.duplicate_reason)
                .cloned()
                .map(kit::secondary_text),
        )
        .into_any_element()
}

/// The owner and file line: the owner's status, then the path and its links.
fn file_line(view: &ReaderView) -> AnyElement {
    let c = colors();
    let line = &view.file_line;
    let (icon, words, color) = &line.status;
    let mut row = kit::h_flex()
        .gap(S)
        .min_w_0()
        .min_h(Density::Read.control())
        .child(kit::status(&kit::Status::new(
            *icon,
            words.clone(),
            theme::color(*color),
        )));
    if let Some((folder, relative)) = &line.file {
        let path = folder.join(relative);
        if line.folder_only {
            let folder = path
                .ancestors()
                .skip(1)
                .find(|folder| folder.is_dir())
                .unwrap_or(folder)
                .to_path_buf();
            if !relative.is_empty() && !line.status.1.contains("deleted") {
                row = row.child(kit::secondary_text(relative.clone()));
            }
            if let Some(url) = crate::design::outcome::file_url(&folder) {
                row = row.child(
                    kit::link("library-show-folder", "Show folder")
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
        } else {
            row = row.child(
                div()
                    .id("library-path")
                    .min_w_0()
                    .flex_shrink_1()
                    .with_tooltip(path.display().to_string())
                    .child(kit::text::path_line(Type::Small, c.muted, relative.clone())),
            );
            if let Some(from) = &line.moved_from {
                row = row.child(kit::secondary_text(from.clone()));
            }
            if line.obsidian {
                row = row.child(kit::OpenFile::Edit(path.clone()).link("library-obsidian"));
            }
            row = row.child(kit::OpenFile::Show(path).link("library-show-file"));
        }
    }
    row.into_any_element()
}

/// The save row: the draft's word, Discard and the reason at the left, Save at the right.
fn save_row(
    view: &ReaderView,
    width: f32,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let row = view.save_row.as_ref()?;
    let reason = row
        .reason
        .as_ref()
        .and_then(|(long, short)| row_reason(window, width, long, short))
        .or(row.lock.clone());
    let (icon, word, color) = &row.word;
    let save = kit::Button::primary_when(row.primary, "library-save", "Save")
        .density(Density::Read)
        .key("Ctrl+S")
        .blocked(row.save_blocked.clone())
        .on_click(kit::clicked(cx, |root| {
            let app = &mut root.app;
            app.library.save(&app.campaigns);
        }));
    Some(
        kit::h_flex()
            .gap(S)
            .min_h(Density::Scan.control())
            .max_w(px(EDITOR_MAX_WIDTH))
            .child(kit::status(&kit::Status::new(
                SharedString::from(icon.clone()),
                word.clone(),
                theme::color(*color),
            )))
            .when(row.discard, |line| {
                line.child(
                    kit::Button::quiet("library-discard", "Discard").on_click(kit::clicked(
                        cx,
                        |root| {
                            root.app.library.discard();
                        },
                    )),
                )
            })
            .children(reason.map(|reason| kit::secondary_text(reason).truncate()))
            .child(div().flex_1())
            .child(save)
            .into_any_element(),
    )
}

/// The reason on the save row (`save_row_with`): its long form when it fits whole beside the
/// widest state word, Discard and Save, else its short form, else none. Measured in the type
/// each part is set in.
fn row_reason(window: &mut Window, width: f32, long: &str, short: &str) -> Option<String> {
    use crate::design::save_row::{InvalidCause, SaveWord};
    let gap = f32::from(S);
    let measure =
        |window: &mut Window, ty: Type, words: &str| f32::from(kit::text::width(window, ty, words));
    let button = |window: &mut Window, words: &str, key: Option<&str>| {
        measure(window, Type::Strong, words)
            + key.map_or(0.0, |key| f32::from(S) + measure(window, Type::Small, key))
            + 2.0 * f32::from(M)
    };
    let word = [
        SaveWord::Invalid(InvalidCause::Incomplete),
        SaveWord::Invalid(InvalidCause::Refused),
        SaveWord::Invalid(InvalidCause::Unreadable),
        SaveWord::New,
        SaveWord::ChangedOnDisk,
        SaveWord::NotSaved,
        SaveWord::Unsaved,
        SaveWord::Saved,
        SaveWord::NoChanges,
    ]
    .into_iter()
    .map(|word| {
        let status = word.status();
        measure(
            window,
            Type::Small,
            &format!("{} {}", status.icon, status.word),
        )
    })
    .fold(0.0, f32::max);
    let room = width.min(EDITOR_MAX_WIDTH)
        - button(window, "Save", Some("Ctrl+S"))
        - word
        - button(window, "Discard", None)
        - 4.0 * gap;
    let fits = |window: &mut Window, words: &str| measure(window, Type::Small, words) <= room;
    if fits(window, long) {
        Some(long.to_owned())
    } else if fits(window, short) {
        Some(short.to_owned())
    } else {
        None
    }
}

/// A notice in the body with its repair.
fn notice(
    at: usize,
    notice: &crate::library::model::BodyNotice,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut message = kit::Message::new(notice.tone, notice.words.clone());
    let mut help = None;
    if let Some((words, blocked, words_help)) = &notice.repair {
        let again = words == "Try again";
        message = message.action(
            kit::Button::secondary(
                ElementId::Name(format!("library-repair-{at}").into()),
                words.clone(),
            )
            .density(Density::Read)
            .blocked(blocked.clone())
            .on_click(kit::clicked(cx, move |root| {
                if again {
                    let ctx = root.ctx.clone();
                    root.app.library.read_again(&ctx, &root.app.campaigns);
                } else {
                    root.app.library.repair();
                }
            })),
        );
        help = words_help.clone();
    }
    kit::v_flex()
        .gap(XS)
        .pb(L)
        .child(message)
        .children(help.map(kit::help))
        .children(notice.details.clone().map(technical_details))
        .into_any_element()
}

/// The system's own words under `Technical details`.
fn technical_details(words: String) -> impl IntoElement {
    let c = colors();
    kit::v_flex()
        .gap(XS)
        .child(kit::secondary_text("Technical details"))
        .child(kit::text(Type::Small, c.faint, words))
}

/// The open entry.
fn entry(
    root: &mut SplatRoot,
    view: ReaderView,
    width: f32,
    footer: Vec<AnyElement>,
    index: &Option<Arc<ContentIndex>>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    root.pages
        .library
        .show_file(root.app.campaigns.active_id(), &view.key);
    let mut head = kit::v_flex()
        .w_full()
        .flex_none()
        .child(toolbar(root, &view, window, cx))
        .child(file_line(&view));
    if let Some(row) = save_row(&view, width, window, cx) {
        head = head.child(row);
        if view.repair_near_save
            && let Some(reason) = view.notices.first()
        {
            head = head.child(
                div()
                    .pb(S)
                    .child(kit::Message::new(reason.tone, reason.words.clone())),
            );
        }
    }
    let body: AnyElement = if let Some(disk) = &view.disk {
        disk_body(&view, disk, cx)
    } else if view.toolbar.source {
        // One editor state per file, kept by the page, so a repair or a new creature can put
        // the caret where `editor_pane` puts it.
        let key = format!("{:?}-{}", view.key.0, view.key.1);
        let handle = match &root.pages.library.editor {
            Some((kept, handle)) if *kept == key => handle.clone(),
            _ => {
                let handle = kit::EditorHandle::new("", window, cx);
                root.pages.library.editor = Some((key.clone(), handle.clone()));
                handle
            }
        };
        if let Some(focus) = root.app.library.take_editor_focus(view.repair_line) {
            use crate::library::model::EditorFocus;
            handle.show_words(view.draft.clone(), window, cx);
            handle.focus(window, cx);
            match focus {
                EditorFocus::Keep => {}
                EditorFocus::Caret(at) => handle.set_caret(at, cx),
                EditorFocus::Select(range) => handle.select(range, cx),
            }
        }
        let editable = view.editable;
        let editor = kit::TextEditor::new(
            ElementId::Name(format!("library-editor-{key}").into()),
            view.draft.clone(),
        )
        .handle(&handle)
        .name("Markdown editor")
        .mono()
        .fill()
        // A built-in entry's source reads and copies, but takes no typing.
        .read_only(!editable)
        .follow_links(view.entry().map(crate::lookup::NoteFile::of))
        .on_note_link(follow_note(index, cx))
        .on_change(cx.listener(move |root, words: &str, _, cx| {
            if editable {
                root.app.library.edit_draft(words);
                cx.notify();
            }
        }));
        div()
            .size_full()
            .max_w(px(EDITOR_MAX_WIDTH))
            .pt(XS)
            .child(editor)
            .into_any_element()
    } else {
        read_body(root, &view, index, window, cx)
    };
    let editing = view.toolbar.source && view.disk.is_none();
    let comparing = view
        .disk
        .as_ref()
        .is_some_and(|disk| disk.disk_text.is_some());
    let choices = (!view.link_choices.is_empty()).then(|| {
        let mut line = kit::flex_row().flex_wrap().gap(S);
        for (at, words) in &view.link_choices {
            let at = *at;
            // The choice's entry by its id and file, found at the press.
            let chosen = root
                .app
                .library
                .links()
                .and_then(|links| links.entry(at))
                .map(|entry| (entry.id, entry.path.clone()));
            let owner = root.app.library.links().and_then(|links| links.owner(at));
            // Its card shows the file, when the link index can name it (`Links::has_card`).
            let to = chosen
                .as_ref()
                .filter(|_| {
                    root.app
                        .library
                        .links()
                        .is_some_and(|links| links.has_card(at))
                })
                .and_then(|(id, path)| Some(index.as_ref()?.entry_link(*id, path)));
            line = line.child(
                kit::Link::object(
                    ElementId::Name(format!("library-link-choice-{at}").into()),
                    words.clone(),
                    to,
                )
                .on_click(kit::clicked(cx, move |root| {
                    if let Some((id, path)) = &chosen {
                        root.app.library.open_link_to(*id, path, owner.as_deref());
                    }
                })),
            );
        }
        line
    });
    let mut pane = kit::Pane::new(ElementId::Name(
        format!("library-reader-{:?}-{}", view.key.0, view.key.1).into(),
    ))
    .flush()
    .scope(&footer::reader_scope())
    .scroll(&root.pages.library.reader_scroll)
    .header(head)
    .children(choices)
    .child(body);
    if editing || comparing {
        pane = pane.fixed();
    }
    if !editing {
        // Read: Ctrl+F finds in the entry's prose. The Markdown editor has no find.
        pane = pane.find(&root.pages.library.find, "Find in entry");
    }
    for line in footer {
        pane = pane.footer(line);
    }
    // The mode row heads the whole entry: Ctrl+Tab from the editor or the prose steps it.
    kit::tabs::scope(div(), "library-mode")
        .flex()
        .flex_col()
        .size_full()
        .min_h_0()
        .relative()
        // The header is outside the pane body's menu room. Give it the
        // full reader height and keep its menu clear of the scroll bar.
        .child(kit::layer::room_start(theme::SCROLL_BAR_WIDTH))
        .child(pane)
        .child(kit::layer::room_end())
        .into_any_element()
}

/// Read: the title with the entry's picture, the body's notices, then the entry as the reader
/// shows it: a stat block, a spell's
/// or an item's facts, class features, related entries and the closed end sections. Its related,
/// feature and spell links open their entries here; a note link in its words opens its entry, or
/// offers its choices.
fn read_body(
    root: &mut SplatRoot,
    view: &ReaderView,
    index: &Option<Arc<ContentIndex>>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut head = kit::v_flex().w_full().max_w(READER_MEASURE).pt(XS).child(
        crate::gui::pages::reader::entry::title_with_art(
            &view.title,
            &view.subtitle,
            view.entry(),
            cx,
        ),
    );
    if let Some(entry) = view.entry()
        && let Some(pin) =
            crate::gui::pages::screen::placement::pin_button(root, entry.id, "library-pin", cx)
    {
        head = head.child(pin);
    }
    if !view.notices.is_empty() {
        head = head.child(kit::gap(L));
    }
    for (at, item) in view.notices.iter().enumerate() {
        head = head.child(notice(at, item, cx));
    }
    let open = kit::on_edit(
        cx,
        |root, link: &crate::gui::pages::reader::entry::EntryLink| {
            root.app
                .library
                .open_link_to(link.id, &link.path, link.owner.as_deref());
        },
    );
    let follow = follow_note(index, cx);
    // The text is kept by the draft's parse, one for each revision of the draft's words.
    let parsed = view.parsed.clone();
    let name = view.name.clone();
    let source = Source {
        path: view.origin.path.clone(),
        owner: view.origin.owner.clone(),
        builtin: view.origin.builtin,
    };
    let owner = ElementId::Name(format!("library-body-{}", view.note).into());
    let reader = EntryView::new(
        owner.clone(),
        (parsed.revision(), parsed.revision()),
        move || {
            let entry = parsed.as_ref().as_ref().ok();
            let body = entry.map_or("", |entry| entry.body.as_ref());
            // The draft's parse read the reading once; the title above reads the same.
            EntryText::read(&name, entry, parsed.reading.clone(), body, source)
        },
        Rc::new(NoLinks),
    )
    .library()
    // The Library draws no value block above the entry.
    .empty_value_block(false)
    .on_open(move |link, window, cx| open(link, window, cx))
    .on_own_note(follow)
    .destinations(library_destination(index, cx))
    .jump_in(&root.pages.library.reader_scroll)
    .lands(root.pages.library.asked.landing())
    .find(&root.pages.library.find);
    let reader = match root.app.library.links() {
        Some(links) => reader.render_with(links, window, cx),
        None => reader.render_with(&NoLinks, window, cx),
    };
    kit::v_flex()
        .w_full()
        .relative()
        .child(kit::markdown::select::entry(
            owner,
            view.entry().map(crate::lookup::NoteFile::of),
        ))
        .child(head)
        .child(reader)
        .child(kit::markdown::select::end())
        .into_any_element()
}

/// A note link pressed in the entry (its reader, or Ctrl+click in its source): the Library opens
/// the note it names, at its heading.
/// Where a link in the Library's reader goes, for its card: a note link by the Library's own
/// rule (`LibraryModel::note_destination`, which its press follows), a bold name by the link
/// index's, as Lookup opens it.
fn library_destination(
    index: &Option<Arc<ContentIndex>>,
    cx: &mut Context<SplatRoot>,
) -> impl Fn(
    &crate::markdown_view::LinkTarget,
    Option<&crate::lookup::NoteFile>,
    &gpui::App,
) -> Option<crate::lookup::card::Destination>
+ 'static {
    let (index, root) = (index.clone(), cx.entity().downgrade());
    move |target, _, cx| {
        let index = index.as_ref()?;
        match target {
            crate::markdown_view::LinkTarget::Note(note) => {
                // The reader draws after the root's render: the root is free to read.
                let root = root.upgrade()?;
                Some(root.read(cx).app.library.note_destination(note, index))
            }
            crate::markdown_view::LinkTarget::Lookup(words) => Some(index.bold_name(words)),
            _ => None,
        }
    }
}

fn follow_note(
    index: &Option<Arc<ContentIndex>>,
    cx: &mut Context<SplatRoot>,
) -> impl Fn(&str, &mut Window, &mut gpui::App) + 'static {
    let link_index = index.clone();
    cx.listener(move |root, note: &str, _, cx| {
        let to = link_index
            .as_ref()
            .map(|index| root.app.library.note_destination(note, index));
        // A link to the file on screen (a heading of this note) jumps in it: the link resolver
        // finds it in the file the link is in, not in a sync copy with its id.
        if let Some(to @ crate::lookup::card::Destination::Object { id, heading, .. }) = &to
            && root.app.library.in_open_file(to)
            && let Some(reading) = root.app.library.reading()
        {
            let column = root.pages.library.reader_scroll.clone();
            root.pages
                .library
                .asked
                .ask(reading, *id, heading.clone(), &column);
            cx.notify();
            return;
        }
        let target = match to {
            Some(crate::lookup::card::Destination::Object { id, heading, .. }) => {
                Some((id, heading))
            }
            _ => None,
        };
        // The heading is the destination's: only a link that opened its entry jumps to it, and
        // the reader that shows the entry (here, or Lookup beside a draft) keeps the request.
        if root.app.library.follow_link(note, link_index.as_deref())
            && let Some((id, heading)) = target
        {
            if root.app.library.peek == Some(id) {
                // Lookup beside a draft shows the entry: Lookup's reader takes the jump.
                let column = root.pages.lookup.jump.scroll(id);
                root.pages.lookup.jump.asked.ask(id, id, heading, &column);
            } else if let Some(reading) = root.app.library.reading()
                && reading.id() == id
            {
                // A heading belongs to the destination's column, even before its first frame.
                root.pages
                    .library
                    .show_file(root.app.campaigns.active_id(), reading.file());
                let column = root.pages.library.reader_scroll.clone();
                root.pages.library.asked.ask(reading, id, heading, &column);
            }
        }
        cx.notify();
    })
}

/// A changed file: its warning with the two choices, then the comparison (or the draft alone
/// when the file has gone, or the system's words when it cannot be read).
fn disk_body(
    view: &ReaderView,
    disk: &crate::library::model::DiskView,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let unread = disk.unread;
    let message = kit::Message::new(disk.tone, disk.words.clone())
        .action(
            kit::Button::secondary("library-disk-keep", disk.keep.clone())
                .density(Density::Read)
                .on_click(kit::clicked(cx, move |root| {
                    if unread {
                        let ctx = root.ctx.clone();
                        root.app.library.read_again(&ctx, &root.app.campaigns);
                    } else {
                        root.app.library.overwrite_with_draft();
                    }
                })),
        )
        .destructive(
            kit::Button::destructive("library-disk-lose", disk.lose.clone())
                .density(Density::Read)
                .on_click(kit::clicked(cx, |root| {
                    root.app.library.lose_draft();
                })),
        );
    let mut body = kit::v_flex()
        .w_full()
        .gap(S)
        .child(div().max_w(READER_MEASURE).child(message));
    if let Some(details) = &disk.details {
        body = body.child(technical_details(details.clone()));
        return body.into_any_element();
    }
    match &disk.disk_text {
        Some(text) => body
            .size_full()
            .child(
                div().flex_1().min_h_0().child(
                    kit::DraftComparison::new(
                        ElementId::Name(
                            format!("library-comparison-{:?}-{}", view.key.0, view.key.1).into(),
                        ),
                        view.draft.clone(),
                        text.clone(),
                    )
                    .source(),
                ),
            )
            .into_any_element(),
        None => body
            .child(kit::group_heading("Your draft", 0, false))
            .child(
                div()
                    .max_w(px(EDITOR_MAX_WIDTH))
                    .p(S)
                    .bg(c.well)
                    .border(HAIRLINE_WIDTH)
                    .border_color(c.field_border)
                    .ty(Type::Mono)
                    .text_color(c.text)
                    .child(SharedString::from(view.draft.clone())),
            )
            .into_any_element(),
    }
}
