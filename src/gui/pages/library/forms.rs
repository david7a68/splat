//! The Library's forms, in the reader's place: New entry (`Library::new_entry`) and Manage
//! packages (`Library::package_form`); and the unregister confirmation (`unregister_dialog`).
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{Density, FORM_WIDTH, L, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Window, div, prelude::FluentBuilder,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// `Choose for this campaign`, its help, then `L`.
fn use_box(
    id: &'static str,
    checked: bool,
    help: &'static str,
    toggle: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    kit::v_flex()
        .gap(XS)
        .pb(L)
        .child(kit::Checkbox::new(id, "Choose for this campaign", checked).on_click(toggle))
        .child(kit::help(help))
}

/// Keep the two actions together after the fields, with room for a reason or preview.
fn package_actions(
    cancel: Option<AnyElement>,
    commit: kit::Button,
    words: Option<String>,
) -> impl IntoElement {
    kit::h_flex()
        .gap(S)
        .pt(XS)
        .children(cancel)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .children(words.map(kit::secondary_text)),
        )
        .child(commit)
}

/// The same forms are available when the campaign has no entries yet.
pub(super) fn active(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let form = match root.app.library.forms() {
        (true, _) => package_form(root, window, cx),
        (_, true) => new_entry(root, window, cx),
        _ => return None,
    };
    // The scroll view clips at the left edge. Keep the padding of a quiet
    // action in the gutter and its words aligned with the fields above it.
    Some(div().pl(S).child(form).into_any_element())
}

pub(super) const NEW_ENTRY: &str = "NewLibraryEntry";

/// The New entry form.
fn new_entry(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let view = {
        let app = &mut root.app;
        app.library.new_entry_view(&app.campaigns)
    };
    let Some(view) = view else {
        return div().into_any_element();
    };
    let blocker = root.app.library.edit_blocker();
    let reason = blocker
        .clone()
        .or_else(|| view.creation.reason().map(str::to_owned));
    let focus_name = root.app.library.take_focus_new_name();
    let folder = folder_field(root, &view.folder, window, cx);
    let create = kit::Button::primary("library-create-entry", "Create entry")
        .key_when("Ctrl+S", root.pages.save.form() == Some(NEW_ENTRY))
        .blocked(reason.clone())
        .on_click(kit::clicked(cx, |root| {
            let app = &mut root.app;
            app.library.create_entry(&app.campaigns);
        }));
    let cancel_label = if root.app.library.entry_draft() {
        if view.name.trim().is_empty() {
            "Discard new entry".to_owned()
        } else {
            format!("Discard “{}”", view.name.trim())
        }
    } else {
        "Cancel".to_owned()
    };
    let cancel = kit::Button::quiet("library-new-cancel", cancel_label)
        .line_start()
        .on_click(kit::clicked(cx, |root| {
            root.app.library.discard_new_entry(&root.app.campaigns);
        }));
    kit::v_flex()
        .key_context(super::super::save::scope(NEW_ENTRY))
        .w_full()
        .max_w(FORM_WIDTH)
        .child(kit::heading(kit::Heading::Panel("New entry"), true))
        .child(kit::secondary_text(
            "Creates the entry, then opens it in the editor.",
        ))
        .child(kit::gap(S))
        .child(kit::field(
            "Entry name",
            None,
            None,
            kit::TextField::new("library-new-name", view.name.clone())
                .name("Entry name")
                .focus(focus_name)
                .on_change(kit::on_edit(cx, |root, words: &str| {
                    root.app.library.set_new_name(words);
                }))
                .on_enter(super::act(cx, |root, _, cx| {
                    let app = &mut root.app;
                    app.library.create_entry(&app.campaigns);
                    cx.notify();
                })),
        ))
        .child(kit::field(
            "Kind",
            crate::library::presentation::kind_help(&view.kind).map(gpui::SharedString::new_static),
            None,
            kit::Dropdown::keyed(
                "library-new-kind",
                "Kind of entry",
                view.kinds,
                Some(view.kind),
            )
            .on_select(kit::on_edit(cx, |root, kind: &String| {
                root.app.library.set_new_kind(kind)
            })),
        ))
        .child(kit::field(
            "Destination",
            None,
            None,
            kit::Dropdown::keyed("library-new-place", "Destination", view.places, view.place)
                .on_select(kit::on_edit(cx, |root, key: &crate::library::OwnerKey| {
                    root.app.library.set_new_place(*key)
                })),
        ))
        .children(view.use_box.map(|checked| {
            use_box(
                "library-new-used",
                checked,
                "Adds this entry to the campaign’s package choices.",
                cx.listener(|root, _, _, cx| {
                    root.app.library.toggle_new_used();
                    cx.notify();
                }),
            )
        }))
        .children(
            view.whole
                .then(|| kit::help("The campaign already includes every entry in this package.")),
        )
        .child(
            kit::field(
                "Folder",
                Some(SharedString::new_static(FOLDER_HELP)),
                None,
                folder,
            )
            .pb(XS),
        )
        .children(reason.map(kit::help))
        .when(blocker.is_some(), |form| {
            form.child(
                kit::Button::quiet("library-return-to-editor", "Return to editor")
                    .line_start()
                    .on_click(kit::clicked(cx, |root| root.app.library.refocus_draft())),
            )
        })
        .children(view.creation.preview().map(|(_, relative, destination)| {
            let words = format!("Will create {destination}/{relative}");
            kit::text::path_line(Type::Small, colors().muted, words.clone())
                .id("library-new-preview")
                .with_tooltip(words)
        }))
        .child(kit::button::form_actions(cancel, create).pt(L))
        .into_any_element()
}

pub(super) const FOLDER_HELP: &str =
    "Choose a folder or type a new one. Splat creates it with the entry.";

/// The New entry folder field (`folder_combo` over the destination's folders and the kind's).
fn folder_field(
    root: &mut SplatRoot,
    value: &str,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    folder_combo(
        root,
        "library-new-folder",
        value,
        |root, kept| {
            let kind = root.app.library.new_kind().to_owned();
            root.app
                .library
                .new_folder_choices_if(&root.app.campaigns, kept)
                .map(|(at, folders)| (at, kind, folders))
        },
        |root, words| root.app.library.set_new_folder(words),
        window,
        cx,
    )
}

/// A folder field: an editable combo whose words are the folder (empty: `Main folder`, its
/// placeholder), with its chevron inside the frame. The chevron's menu offers `Main folder`, then
/// the folders already there whose names hold the words. `read` gives the folders (with the root
/// and kind they were read for) unless the kept ones are for the same root and kind; they are read
/// when the menu opens and kept only while it stays open, so a folder made meanwhile shows at the
/// next open. One field's menu is open at a time, and the kept folders are that field's
/// (`State::folders`).
pub(super) fn folder_combo(
    root: &mut SplatRoot,
    id: &'static str,
    value: &str,
    read: impl FnOnce(&SplatRoot, Option<(&Path, &str)>) -> Option<(PathBuf, String, Vec<String>)>,
    set: impl Fn(&mut SplatRoot, &str) + Clone + 'static,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let menu = ElementId::Name(format!("{id}-menu").into());
    if kit::menu::is_open(&menu, window, cx) {
        let kept = root
            .pages
            .library
            .folders
            .as_ref()
            .and_then(|(owner, at, kind, _)| {
                (*owner == id).then_some((at.as_path(), kind.as_str()))
            });
        if let Some((at, kind, folders)) = read(root, kept) {
            root.pages.library.folders = Some((id, at, kind, Arc::new(folders)));
        }
    } else if root
        .pages
        .library
        .folders
        .as_ref()
        .is_some_and(|(owner, ..)| *owner == id)
    {
        root.pages.library.folders = None;
    }
    let query = if id == "library-new-folder" && root.app.library.default_folder() {
        String::new()
    } else {
        value.to_lowercase()
    };
    let main = set.clone();
    let mut suggestions = kit::MenuButton::new(
        menu,
        kit::Button::quiet(ElementId::Name(format!("{id}-suggest").into()), "")
            .icon(crate::gui::icons::DOWN)
            .density(Density::Read)
            .name("Suggestions for Folder"),
    )
    .item(
        kit::MenuItem::new("Main folder")
            .checked(value.is_empty())
            .on_click(kit::clicked(cx, move |root| {
                main(root, "");
            })),
    );
    if let Some((_, _, _, folders)) = root
        .pages
        .library
        .folders
        .as_ref()
        .filter(|(owner, ..)| *owner == id)
    {
        for folder in folders
            .iter()
            .filter(|folder| folder.to_lowercase().contains(&query))
        {
            let chosen = folder.clone();
            let set = set.clone();
            suggestions = suggestions.item(
                kit::MenuItem::new(folder.clone())
                    .checked(value == folder.as_str())
                    .on_click(kit::clicked(cx, move |root| {
                        set(root, &chosen);
                    })),
            );
        }
    }
    let field = kit::TextField::new(id, value.to_owned())
        .name("Folder")
        .placeholder("Main folder")
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            set(root, words);
        }));
    suggestions.in_field(field).into_any_element()
}

/// Manage packages: add a package folder (or register a copy), make a new package, and the
/// registered packages with their menus.
fn package_form(
    root: &mut SplatRoot,
    _window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let view = {
        let app = &mut root.app;
        app.library.package_form_view(&app.campaigns)
    };
    let focus_name = root.app.library.take_focus_package_name();
    let mut form = kit::v_flex()
        .w_full()
        .max_w(FORM_WIDTH)
        .child(kit::heading(kit::Heading::Panel("Manage packages"), true))
        // Where the DM first meets the word: what a package is.
        .child(kit::help(crate::library::presentation::PACKAGE_MEANS))
        .child(kit::group_heading("Add a package folder", 0, false))
        .child(kit::secondary_text("Package folder"))
        .child(
            kit::h_flex()
                .gap(S)
                .pt(XS)
                .child(
                    div().flex_1().min_w_0().child(
                        kit::TextField::new("library-package-folder", view.path.clone())
                            .name("Package folder")
                            .on_enter(super::act(cx, |root, _, cx| {
                                let app = &mut root.app;
                                if app
                                    .library
                                    .package_form_view(&app.campaigns)
                                    .add_blocked
                                    .is_none()
                                {
                                    app.library.add_package_folder(&mut app.campaigns);
                                }
                                cx.notify();
                            }))
                            .on_change(kit::on_edit(cx, |root, words: &str| {
                                root.app.library.set_package_path(words);
                            })),
                    ),
                )
                .child(
                    kit::Button::secondary("library-package-browse", "Browse…")
                        .blocked(view.browse_blocked.clone())
                        .on_click(kit::clicked(cx, |root| {
                            root.app.library.browse_package_path();
                        })),
                ),
        )
        .child(package_actions(
            (!view.path.is_empty() && !view.copy.as_ref().is_some_and(|copy| copy.naming)).then(
                || {
                    kit::Button::quiet("library-clear-path", "Clear folder")
                        .density(Density::Read)
                        .line_start()
                        .on_click(kit::clicked(cx, |root| {
                            root.app.library.set_package_path("")
                        }))
                        .into_any_element()
                },
            ),
            kit::Button::secondary("library-add-folder", "Add folder")
                .blocked(view.add_blocked.clone())
                .on_click(kit::clicked(cx, |root| {
                    let app = &mut root.app;
                    app.library.add_package_folder(&mut app.campaigns);
                })),
            view.add_blocked.clone(),
        ));
    if let Some(copy) = &view.copy {
        form = form.child(kit::gap(L));
        let warning = kit::Message::new(kit::Tone::Warning, copy.warning.clone());
        if copy.naming {
            form = form
                .child(warning)
                .child(kit::group_heading("Register a copy", 0, false));
            if let Some(chosen) = copy.chosen {
                form = form.child(use_box(
                    "library-copy-used",
                    chosen,
                    copy.help,
                    cx.listener(|root, _, _, cx| {
                        root.app.library.toggle_copy_used();
                        cx.notify();
                    }),
                ));
            }
            let register = kit::Button::primary("library-register", "Register")
                .blocked(copy.register_blocked.clone())
                .on_click(kit::clicked(cx, |root| {
                    let app = &mut root.app;
                    app.library.register_copied_package(&mut app.campaigns);
                }));
            form = form
                .child(kit::secondary_text("New package name"))
                .child(
                    kit::h_flex().gap(S).pt(XS).child(
                        div().flex_1().min_w_0().child(
                            kit::TextField::new("library-copy-name", copy.name.clone())
                                .name("New package name")
                                .on_enter(super::act(cx, |root, _, cx| {
                                    let app = &mut root.app;
                                    if app
                                        .library
                                        .package_form_view(&app.campaigns)
                                        .copy
                                        .is_some_and(|copy| {
                                            copy.naming && copy.register_blocked.is_none()
                                        })
                                    {
                                        app.library.register_copied_package(&mut app.campaigns);
                                    }
                                    cx.notify();
                                }))
                                .on_change(kit::on_edit(cx, |root, words: &str| {
                                    root.app.library.set_copy_name(words);
                                })),
                        ),
                    ),
                )
                .child(package_actions(
                    Some(
                        kit::Button::quiet("library-copy-cancel", "Cancel")
                            .density(Density::Read)
                            .line_start()
                            .on_click(kit::clicked(cx, |root| {
                                root.app.library.cancel_copy_name();
                            }))
                            .into_any_element(),
                    ),
                    register,
                    copy.register_blocked.clone(),
                ));
        } else {
            form = form.child(
                warning.action(
                    kit::Button::secondary("library-copy-repair", "Register as a new package")
                        .density(Density::Read)
                        .blocked(copy.repair_blocked.clone())
                        .on_click(kit::clicked(cx, |root| {
                            root.app.library.open_copy_name();
                        })),
                ),
            );
        }
        form = form
            .child(kit::gap(S))
            // The id is for a bug report, not the DM's choice: it starts closed.
            .child(
                kit::QuietSection::new("library-copy-technical", "Technical details")
                    .child(kit::text(Type::Small, c.faint, copy.id.clone())),
            );
    }
    if view.copy.as_ref().is_none_or(|copy| !copy.naming) {
        let create = kit::Button::primary("library-create-package", "Create package")
            .blocked(view.creation.reason())
            .on_click(kit::clicked(cx, |root| {
                let app = &mut root.app;
                app.library.create_package(&mut app.campaigns);
            }));
        form = form
            .child(kit::group_heading("New package", 0, false))
            .child(kit::field(
                "Name",
                None,
                None,
                kit::TextField::new("library-package-name", view.name.clone())
                    .focus(focus_name)
                    .name("Name")
                    .on_enter(super::act(cx, |root, _, cx| {
                        let app = &mut root.app;
                        if app
                            .library
                            .package_form_view(&app.campaigns)
                            .creation
                            .reason()
                            .is_none()
                        {
                            app.library.create_package(&mut app.campaigns);
                        }
                        cx.notify();
                    }))
                    .on_change(kit::on_edit(cx, |root, words: &str| {
                        root.app.library.set_package_name(words);
                    })),
            ))
            .children(view.chosen.map(|chosen| {
                use_box(
                    "library-package-used",
                    chosen,
                    "Uses every entry in this package, including future entries.",
                    cx.listener(|root, _, _, cx| {
                        root.app.library.toggle_package_used();
                        cx.notify();
                    }),
                )
            }))
            .child(kit::secondary_text("Parent folder"))
            .child(
                kit::h_flex()
                    .gap(S)
                    .pt(XS)
                    .child(
                        div().flex_1().min_w_0().child(
                            kit::TextField::new("library-package-parent", view.folder.clone())
                                .name("Parent folder")
                                .on_enter(super::act(cx, |root, _, cx| {
                                    let app = &mut root.app;
                                    if app
                                        .library
                                        .package_form_view(&app.campaigns)
                                        .creation
                                        .reason()
                                        .is_none()
                                    {
                                        app.library.create_package(&mut app.campaigns);
                                    }
                                    cx.notify();
                                }))
                                .on_change(kit::on_edit(cx, |root, words: &str| {
                                    let app = &mut root.app;
                                    app.library.set_package_folder(words, &app.campaigns);
                                })),
                        ),
                    )
                    .child(
                        kit::Button::secondary("library-package-parent-browse", "Browse…")
                            .on_click(kit::clicked(cx, |root| {
                                root.app.library.browse_package_folder();
                            })),
                    ),
            )
            .child(package_actions(
                view.clear.then(|| {
                    kit::Button::quiet("library-package-clear", "Clear")
                        .density(Density::Read)
                        .line_start()
                        .on_click(kit::clicked(cx, |root| {
                            root.app.library.clear_package();
                        }))
                        .into_any_element()
                }),
                create,
                view.creation
                    .reason()
                    .map(str::to_owned)
                    .or_else(|| view.creation.preview()),
            ));
    }
    form = form
        .child(kit::group_heading("Registered packages", 0, false))
        .child(kit::rule());
    if view.registered.is_empty() {
        form = form.child(kit::text(Type::Body, c.muted, "None yet."));
    }
    for (id, name, path) in &view.registered {
        let id = *id;
        let name: SharedString = name.clone().into();
        form = form
            .child(
                kit::h_flex()
                    .gap(S)
                    .py(XS)
                    .child(
                        kit::v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(kit::text(Type::Strong, c.text, name.clone()))
                            .child(kit::secondary_text(path.clone())),
                    )
                    .child(
                        kit::Button::quiet(
                            ElementId::Name(format!("library-unregister-{id}").into()),
                            "Unregister",
                        )
                        .name(format!("Unregister {name}"))
                        .blocked(view.unregister_blocked.clone())
                        .on_click(kit::clicked(cx, move |root| {
                            let app = &mut root.app;
                            app.library.ask_unregister(id, &mut app.campaigns);
                        })),
                    ),
            )
            .child(kit::rule());
    }
    div()
        .id("library-package-form")
        .child(
            form.child(
                kit::Button::quiet("library-packages-close", "Close")
                    .line_start()
                    .name("Close the package form")
                    .on_click(kit::clicked(cx, |root| {
                        root.app.library.close_package_form();
                    })),
            ),
        )
        .into_any_element()
}

/// Unregister <package>?: what leaves, who uses it, where the files stay.
pub(super) fn unregister_dialog(
    root: &mut SplatRoot,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let view = root.app.library.unregister_view()?;
    Some(
        kit::Dialog::new("library-unregister", view.title)
            .child(kit::body_text(view.words))
            .children(view.users.map(kit::body_text))
            .child(kit::help(view.folder))
            .destructive(
                kit::Button::destructive("library-unregister-confirm", "Unregister").on_click(
                    kit::clicked(cx, |root| {
                        let app = &mut root.app;
                        app.library.confirm_unregister(&mut app.campaigns);
                    }),
                ),
            )
            .action(
                kit::Button::secondary("library-unregister-keep", "Keep the package").on_click(
                    kit::clicked(cx, |root| {
                        root.app.library.keep_package();
                    }),
                ),
            )
            .on_escape(super::act(cx, |root, _, cx| {
                root.app.library.keep_package();
                cx.notify();
            }))
            .present(window, cx),
    )
}
