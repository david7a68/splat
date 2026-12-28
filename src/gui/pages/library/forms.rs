//! The forms of the Library, in the reader's place: a new entry, and the packages.
use crate::gui::pages::save::{self, Single};
use crate::gui::theme::{DIALOG_INSET, Density, FORM_WIDTH, L, S, Type, TypeFace, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::library::{
    self, Form, Library, NewEntry, Owner, OwnerKey, PackageFocus,
    presentation::{NEW_KINDS, PACKAGE_MEANS, RARE_KINDS, kind_help},
};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Window, div,
};
use std::path::{Path, PathBuf};

pub(super) const FOLDER_HELP: &str =
    "Choose a folder or type a new one. Splat creates it with the entry.";
const WHOLE: &str = "Uses every entry in this package, also the ones that you add later.";

fn use_box(
    id: &'static str,
    checked: bool,
    help: &'static str,
    toggle: impl Fn(&mut Library) + 'static,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let toggle = cx.listener(move |root, _, _, cx| {
        toggle(&mut root.app.library);
        cx.notify();
    });
    kit::v_flex()
        .gap(XS)
        .pb(L)
        .child(kit::Checkbox::new(id, "Choose for this campaign", checked).on_click(toggle))
        .child(kit::help(help))
}

fn quiet(
    id: impl Into<ElementId>,
    label: &'static str,
    press: impl Fn(&mut SplatRoot) + 'static,
    cx: &mut Context<SplatRoot>,
) -> kit::Button {
    kit::Button::quiet(id, label).on_click(kit::clicked(cx, press))
}

/// The last line of a part of the package form: what its button does, or why it waits.
fn actions(
    cancel: Option<kit::Button>,
    commit: kit::Button,
    words: Option<String>,
) -> impl IntoElement {
    let cancel = cancel.map(|cancel| cancel.density(Density::Read));
    kit::button::form_with_hint(cancel, words.map(kit::secondary_text), commit).pt(XS)
}

pub(super) fn active(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let form = match root.app.library.form {
        Form::Packages => package_form(root, cx),
        Form::Entry => new_entry(root, window, cx),
        Form::Closed => return None,
    };
    let leave = kit::on_window_act(cx, super::dismiss);
    Some(
        kit::pane_step::page_form(Default::default(), leave)
            .pl(S)
            .child(form)
            .into_any_element(),
    )
}

pub(super) fn owns_save(root: &SplatRoot) -> bool {
    root.pages.save.in_form(Single::NewEntry)
}

fn new_entry(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let focus = std::mem::take(&mut root.app.library.focus_new_name);
    let (library, campaigns) = (&root.app.library, &root.app.campaigns);
    let form = library.new_entry.clone();
    let owner = library.new_owner(campaigns);
    let holds_all = library.whole_package(owner.as_ref());
    let choose =
        !holds_all && campaigns.active_id().is_some() && matches!(owner, Some(Owner::Package(_)));
    let destination = match (library.create_blocked(campaigns), &owner) {
        (Some(why), _) => Err(why),
        (_, Some(Owner::Campaign(to))) => Ok(format!("{}/{}", to.name, form.path())),
        (_, owner) => {
            let name = owner.as_ref().map_or("", |owner| owner.source());
            Ok(format!("{name}/{}", form.path()))
        }
    };
    let waits = library.page_locked().is_some();
    let taken = library.name_taken(campaigns);
    let places = Library::new_places(campaigns);
    let kinds = NEW_KINDS
        .iter()
        .map(|(kind, word, _)| ((*kind).to_owned(), (*word).to_owned()));
    let edit = |root: &mut SplatRoot, change: &dyn Fn(&mut NewEntry)| {
        root.app.library.edit_new_entry(|form| change(form));
    };
    let folder = folder_combo(
        root,
        "library-new-folder",
        &form.folder,
        library::kind_folder(&form.kind),
        owner
            .as_ref()
            .and_then(|owner| owner.root().map(Path::to_owned)),
        move |root, words| edit(root, &|form| form.set_folder(words)),
        window,
        cx,
    );
    let create = |root: &mut SplatRoot| root.app.library.create_entry(&root.app.campaigns);
    let commit = kit::Button::primary("library-create-entry", "Create entry")
        .key_when("Ctrl+S", owns_save(root))
        .on_click(kit::clicked(cx, create));
    let dismiss = if form.changed() { "Discard" } else { "Cancel" };
    let close = |root: &mut SplatRoot| root.app.library.close_new_entry();
    let cancel = quiet("library-new-cancel", dismiss, close, cx)
        .name(form.dismiss_label())
        .fit();
    let name = kit::TextField::new("library-new-name", form.name)
        .name("Entry name")
        .focus(focus)
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            edit(root, &|form| words.clone_into(&mut form.name));
        }))
        .on_enter(kit::on_act(cx, create));
    let help = kind_help(&form.kind).map(SharedString::new_static);
    let kind = kit::Dropdown::keyed("library-new-kind", "Kind of entry", kinds, Some(form.kind))
        .group_at(RARE_KINDS)
        .letters()
        .on_select(kit::on_edit(cx, move |root, kind: &String| {
            edit(root, &|form| form.set_kind(kind))
        }));
    let place = owner.as_ref().map(Owner::key);
    let place = kit::Dropdown::keyed("library-new-place", "Destination", places, place)
        .letters()
        .on_select(kit::on_edit(cx, move |root, key: &OwnerKey| {
            edit(root, &|form| form.destination = Some(*key));
        }));
    let used = choose.then(|| {
        use_box(
            "library-new-used",
            !form.not_used,
            "Adds this entry to the campaign’s package choices.",
            |library| library.edit_new_entry(|form| form.not_used = !form.not_used),
            cx,
        )
    });
    let folder_help = Some(SharedString::new_static(FOLDER_HELP));
    let whole = "The campaign already includes every entry in this package.";
    let place_help = holds_all.then(|| SharedString::new_static(whole));
    let instead = if waits {
        let back = |root: &mut SplatRoot| root.app.library.refocus_draft();
        let id = "library-return-to-editor";
        Some(quiet(id, "Return to editor", back, cx))
    } else if taken {
        // The button goes with the form, so the keyboard goes to the list.
        let open = |root: &mut SplatRoot| {
            root.app.library.open_taken(&root.app.campaigns);
            root.pages.library.to_list = true;
        };
        Some(quiet("library-open-taken", "Open it", open, cx))
    } else {
        None
    };
    kit::v_flex()
        .key_context(save::scope(Single::NewEntry))
        .w_full()
        .max_w(FORM_WIDTH)
        .child(kit::heading(Type::Heading, "New entry", true))
        .child(kit::secondary_text(
            "Creates the entry, then opens it in the editor.",
        ))
        .child(kit::gap(S))
        .child(kit::field("Entry name", None, None, name))
        .child(kit::field("Kind", help, None, kind))
        .child(kit::field("Destination", place_help, None, place))
        .children(used)
        .child(kit::field("Folder", folder_help, None, folder).pb(XS))
        .child(kit::button::create_or(cancel, commit, destination, instead))
        .into_any_element()
}

/// A folder field with a menu of the folders at `place`. The menu shows those that hold the words
/// of the field, and all of them for the `usual` folder.
#[allow(clippy::too_many_arguments, reason = "one field, two forms")]
pub(super) fn folder_combo(
    root: &mut SplatRoot,
    id: &'static str,
    value: &str,
    usual: &'static str,
    place: Option<PathBuf>,
    set: impl Fn(&mut SplatRoot, &str) + Clone + 'static,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let menu = ElementId::from(format!("{id}-menu"));
    let kept = &mut root.pages.library.folders;
    let open = kit::menu::is_open(&menu, window, cx);
    match place.filter(|_| open) {
        Some(at) => {
            let key = (id, at, usual);
            if kept.as_ref().is_none_or(|(old, _)| *old != key) {
                let folders = library::folder_choices(&key.1, usual);
                *kept = Some((key, folders));
            }
        }
        None => *kept = kept.take().filter(|((owner, ..), _)| *owner != id),
    }
    let folders = kept.iter().filter(|((owner, ..), _)| *owner == id);
    let folders = folders.flat_map(|(_, folders)| folders.iter());
    let query = value.to_lowercase();
    let folders = folders.filter(|folder| value == usual || folder.to_lowercase().contains(&query));
    let words = "Suggestions for Folder";
    let button = kit::IconButton::new(format!("{id}-suggest"), icons::DOWN, words);
    let main = [("Main folder", "")].into_iter();
    let choices = main.chain(folders.map(|folder| (folder.as_str(), folder.as_str())));
    let suggestions = choices.fold(
        kit::MenuButton::new(menu, button),
        |menu, (label, folder)| {
            let (set, chosen) = (set.clone(), folder.to_owned());
            menu.item(
                kit::MenuItem::new(label.to_owned())
                    .checked(value == folder)
                    .on_click(kit::clicked(cx, move |root| set(root, &chosen))),
            )
        },
    );
    let field = kit::TextField::new(id, value.to_owned())
        .name("Folder")
        .placeholder("Main folder")
        .on_change(kit::on_edit(cx, move |root, words: &str| set(root, words)));
    suggestions.in_field(field).into_any_element()
}

/// The folder to add, and what to do with a copy of a registered package.
fn add_folder(
    root: &SplatRoot,
    focus: bool,
    mut form: gpui::Div,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let (library, campaigns) = (&root.app.library, &root.app.campaigns);
    let package = &library.package;
    let add = |root: &mut SplatRoot| {
        root.app.library.add_package_folder(&mut root.app.campaigns);
    };
    let locked = library.page_locked();
    let browse = |root: &mut SplatRoot| {
        if let Some(path) = crate::hermetic::pick_folder(None) {
            root.app
                .library
                .set_package_path(&path.display().to_string());
        }
    };
    let folder = kit::TextField::new("library-package-folder", package.path.clone())
        .focus(focus)
        .name("Package folder")
        .on_enter(kit::on_act(cx, add))
        .on_change(kit::on_edit(cx, |root, words: &str| {
            root.app.library.set_package_path(words);
        }))
        .with_browse("library-package-browse", |button| {
            let waits = locked.map(|_| "Browse waits for the reason below.");
            button.blocked(waits).on_click(kit::clicked(cx, browse))
        });
    let refused = package.refused.clone().map(Into::into);
    let blocked = library.add_blocked();
    let commit = kit::Button::secondary("library-add-folder", "Add folder")
        .blocked(blocked)
        .on_click(kit::clicked(cx, add));
    form = form
        .child(kit::group_heading("Add a package folder", 0, false))
        .child(kit::field("Package folder", None, refused, folder).pb_0())
        .child(actions(None, commit, blocked.map(str::to_owned)));
    let Some(copy) = &package.copy else {
        return form;
    };
    let original = campaigns.registered_module(copy.id).unwrap_or(copy);
    let warning = format!("This folder is a copy of {}.", original.name);
    let warning = kit::Message::new(kit::Tone::Warning, warning);
    form = form.child(kit::gap(L));
    if package.naming {
        let warning = warning.detail(kit::secondary_text(
            "Splat gives the copy new IDs and keys and updates its internal links. The original folder stays unchanged.",
        ));
        let chosen = !package.copy_not_used;
        let original_chosen = library.loaded.as_ref().is_some_and(|loaded| {
            loaded.whole.contains(&copy.id)
                || loaded
                    .index()
                    .package_count(copy.id)
                    .is_some_and(|count| count.chosen > 0)
        });
        let help = match chosen {
            true => WHOLE,
            false if original_chosen => {
                "This campaign keeps the original. Splat adds the copy, but does not choose it."
            }
            false => "Splat adds the copy without changing this campaign’s choices.",
        };
        let used = campaigns.active_id().is_some().then(|| {
            let toggle = |library: &mut Library| {
                library.package.copy_not_used = !library.package.copy_not_used;
            };
            use_box("library-copy-used", chosen, help, toggle, cx)
        });
        let register = |root: &mut SplatRoot| {
            let app = &mut root.app;
            app.library.register_copied_package(&mut app.campaigns);
        };
        let blocked = library.register_blocked();
        let name = kit::TextField::new("library-copy-name", package.copy_name.clone())
            .name("New package name")
            .on_enter(kit::on_act(cx, register))
            .on_change(kit::on_edit(cx, |root, words: &str| {
                words.clone_into(&mut root.app.library.package.copy_name);
            }));
        let cancel = |root: &mut SplatRoot| root.app.library.package.naming = false;
        let cancel = quiet("library-copy-cancel", "Cancel", cancel, cx);
        let commit = kit::Button::primary("library-register", "Add package")
            .blocked(blocked)
            .on_click(kit::clicked(cx, register));
        form = form
            .child(warning)
            .child(kit::group_heading("Add a copy", 0, false))
            .children(used)
            .child(kit::secondary_text("New package name"))
            .child(div().pt(XS).child(name))
            .child(actions(Some(cancel), commit, blocked.map(str::to_owned)));
    } else {
        let repair = kit::Button::secondary("library-copy-repair", "Add as a new package")
            .density(Density::Read)
            .blocked(locked)
            .on_click(kit::clicked(cx, |root| {
                root.app.library.package.naming = true;
            }));
        form = form.child(warning.action(repair));
    }
    form
}

fn new_package(
    root: &SplatRoot,
    focus: bool,
    form: gpui::Div,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let (library, campaigns) = (&root.app.library, &root.app.campaigns);
    let creation = &library.package.creation;
    let create = |root: &mut SplatRoot| {
        root.app.library.create_package(&mut root.app.campaigns);
    };
    let name = kit::TextField::new("library-package-name", creation.name.clone())
        .focus(focus)
        .name("Name")
        .on_enter(kit::on_act(cx, create))
        .on_change(kit::on_edit(cx, |root, words: &str| {
            let library = &mut root.app.library;
            library.edit_new_package(|form| words.clone_into(&mut form.name));
        }));
    let used = campaigns.active_id().is_some().then(|| {
        let toggle = |library: &mut Library| {
            library.edit_new_package(|form| form.not_used = !form.not_used);
        };
        use_box(
            "library-package-used",
            !creation.not_used,
            WHOLE,
            toggle,
            cx,
        )
    });
    let set_folder = |root: &mut SplatRoot, folder: &Path| {
        let library = &mut root.app.library;
        // A path compares equal with and without its last slash.
        if folder.as_os_str() != library.package_parent(&root.app.campaigns).as_os_str() {
            library.edit_new_package(|form| form.folder = Some(folder.to_owned()));
        }
    };
    let parent = library.package_parent(campaigns).display().to_string();
    let parent = kit::TextField::new("library-package-parent", parent)
        .name("Parent folder")
        .on_enter(kit::on_act(cx, create))
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            set_folder(root, Path::new(words));
        }))
        .with_browse("library-package-parent-browse", |button| {
            button.on_click(kit::clicked(cx, move |root| {
                if let Some(path) = crate::hermetic::pick_folder(None) {
                    set_folder(root, &path);
                }
            }))
        });
    let discard = creation.changed().then(|| {
        let discard = |root: &mut SplatRoot| root.app.library.discard_package();
        quiet("library-package-discard", "Discard", discard, cx).name("Discard new package")
    });
    let (folder, blocked) = library.new_package(campaigns);
    let commit = kit::Button::primary("library-create-package", "Create package")
        .blocked(blocked)
        .on_click(kit::clicked(cx, create));
    let words = match blocked {
        Some(why) => why.to_owned(),
        None => format!("Will create {}", folder.display()),
    };
    form.child(kit::group_heading("New package", 0, false))
        .child(kit::field("Name", None, None, name))
        .children(used)
        .child(kit::secondary_text("Parent folder"))
        .child(parent.pt(XS))
        .child(actions(discard, commit, Some(words)))
}

fn package_form(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let focus = root.app.library.focus_package.take();
    let mut form = kit::v_flex()
        .w_full()
        .max_w(FORM_WIDTH)
        .child(kit::heading(Type::Heading, "Manage packages", true))
        .child(kit::help(PACKAGE_MEANS));
    form = add_folder(root, focus == Some(PackageFocus::Folder), form, cx);
    let library = &root.app.library;
    if !library.package.naming {
        form = new_package(root, focus == Some(PackageFocus::Name), form, cx);
    }
    form = form
        .child(kit::group_heading("Your packages", 0, false))
        .child(kit::rule());
    if root.app.campaigns.modules().is_empty() {
        form = form.child(kit::text(Type::Body, c.muted, "None yet."));
    }
    for (module, label) in root.app.campaigns.labeled_packages() {
        let (id, path) = (module.id, module.path.display().to_string());
        let module = module.clone();
        let unregister = move |root: &mut SplatRoot| {
            let app = &mut root.app;
            let losing = app.encounters.with_creatures_of(module.id);
            app.library.unregister(&module, losing, &mut app.campaigns);
        };
        let show = move |root: &mut SplatRoot| {
            let library = &mut root.app.library;
            library.form = Form::Closed;
            library.choose_scope(library::Scope::Package(id));
        };
        let show = quiet(format!("library-show-{id}"), "Show entries", show, cx)
            .name(format!("Show the entries of {label}"));
        let id = format!("library-unregister-{id}");
        let button = quiet(id, "Remove from Splat", unregister, cx)
            .name(format!("Remove {label} from Splat"))
            .blocked(library.page_locked());
        let words = kit::v_flex()
            .flex_1()
            .min_w_0()
            .child(kit::text(Type::Strong, c.text, label))
            .child(kit::secondary_text(path));
        form = form
            .child(
                kit::h_flex()
                    .gap(S)
                    .py(XS)
                    .child(words)
                    .child(show)
                    .child(button),
            )
            .child(kit::rule());
    }
    let close = kit::Button::quiet("library-packages-close", "Close")
        .name("Close the package form")
        .on_click(cx.listener(|root, _, window, cx| {
            root.app.library.form = Form::Closed;
            root.back_from_form(window, cx);
            cx.notify();
        }));
    form.child(kit::button::line([close])).into_any_element()
}

/// A roster may be one of thousands. Only build the names on this page, and let the
/// dialog scroll if a long name wraps.
pub(super) fn removal(
    root: &SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let removal = root.app.library.removal.upgrade()?;
    let id = removal.id;
    let close = |root: &mut SplatRoot| root.app.library.removal = Default::default();
    // A result can open above a form. Return to the control that had the keyboard,
    // which a pointer press on the result leaves in place.
    let key = kit::acts::control("library-removal", "opener", id);
    let opener = window.use_keyed_state(key, cx, |window, cx| kit::pane_step::holder(window, cx));
    let leave = move |root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>| {
        close(root);
        if let Some(control) = opener.read(cx).clone().filter(|f| f.is_rendered(window)) {
            kit::focus::restored(&control, window, cx);
            window.focus(&control, cx);
        }
        cx.notify();
    };
    let escape = kit::on_window_act(cx, leave.clone());
    let back = kit::Button::quiet("library-removal-close", "Close")
        .on_click(cx.listener(move |root, _, window, cx| leave(root, window, cx)));
    let label = format!("Undo remove {}", removal.label);
    let undo = kit::Button::quiet("library-removal-undo", "Undo")
        .name(label.clone())
        .hint(label);
    let press = kit::on_act(cx, move |root| {
        close(root);
        super::super::world::protect(root);
        crate::design::acts::undo(
            &mut root.app as &mut library::World,
            |desk| &mut desk.library().0.acts,
            id,
        );
    });
    let title = format!("Where you used “{}”", removal.label);
    let mut dialog = kit::Dialog::new("library-removal", title)
        .on_escape(escape)
        .action(back)
        .action(kit::undo_button(undo, press));
    let total = removal.names.iter().map(Vec::len).sum::<usize>();
    let room = window.viewport_size().height - (DIALOG_INSET + L) * 2.;
    let controls = Type::Section.line_px() + Density::Scan.control() * 2. + S * 3.;
    let headings = (Type::Group.line_px() + L + XS * 2.) * 3.;
    let size = ((room - controls - headings) / (Type::Body.line_px() + XS)).max(1.) as usize;
    let key = kit::acts::control("library-removal", "start", id);
    let page = window.use_keyed_state(key, cx, |_, _| 0_usize);
    let start = *page.read(cx) / size * size;
    let end = (start + size).min(total);
    if total > size {
        let next = (end < total).then_some(end);
        let turn = window.listener_for(&page, |start, &to, _, cx| {
            *start = to;
            cx.notify();
        });
        let pager = kit::Pager::new("library-removal-page", start.checked_sub(size), next)
            .count(format!("{}–{end} of {total}", start + 1))
            .on_turn(turn);
        dialog = dialog.child(pager);
    }
    let mut offset = 0;
    let headings = [
        "Campaigns",
        "Encounters in this campaign",
        "Groups in this campaign",
    ];
    for (heading, names) in headings.into_iter().zip(&removal.names) {
        let from = start.saturating_sub(offset);
        let to = end.saturating_sub(offset).min(names.len());
        if from < to {
            dialog = dialog
                .child(kit::group_heading(heading, names.len(), offset <= start))
                .children(names[from..to].iter().cloned().map(kit::body_text));
        }
        offset += names.len();
    }
    Some(dialog.present(window, cx))
}
