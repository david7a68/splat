//! The same kit examples in a standalone window and in the test shell. The host
//! supplies the samples, never a campaign or a route to a campaign operation.
use super::{icons, kit, theme};
use crate::design::{
    outcome::{Done, Messages, PaneFrame, Verb},
    results,
};
use crate::gui::kit::{flex_row, v_flex, wrapping_row};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, px,
};
use theme::{L, Type, colors};

mod layouts;
mod native;

#[cfg(test)]
mod tests;

/// Open the developer gallery in its own process, using only in-memory sample data.
pub fn run() {
    super::run_window(
        "Splat kit gallery",
        "splat-kit-gallery",
        super::default_bounds,
        native::Browser::new,
    );
}

pub(super) trait Host: 'static {
    fn gallery(&self) -> &Gallery;
    fn gallery_mut(&mut self) -> &mut Gallery;
    fn page_focus(&self) -> &gpui::FocusHandle;
    fn room(&self, window: &Window, _: &gpui::App) -> gpui::Pixels {
        window.viewport_size().width - theme::M * 2.0
    }
}

/// Only the gallery can create a list with a temporary splitter.
pub(crate) struct Sample(());

#[cfg(test)]
impl Host for super::SplatRoot {
    fn page_focus(&self) -> &gpui::FocusHandle {
        &self.focus
    }

    fn gallery(&self) -> &Gallery {
        self.gallery.as_ref().expect("the gallery page is open")
    }

    fn gallery_mut(&mut self) -> &mut Gallery {
        self.gallery.as_mut().expect("the gallery page is open")
    }

    fn room(&self, window: &Window, cx: &gpui::App) -> gpui::Pixels {
        self.page_width(window, cx)
    }
}

#[derive(Default, Copy, Clone, PartialEq, Eq)]
enum Page {
    #[default]
    Controls,
    Editor,
    Settings,
}

struct Reference {
    name: gpui::SharedString,
    spell: crate::library::reader::SpellDisplay,
    reveal: std::cell::Cell<bool>,
}

/// What the gallery's parts edit.
#[derive(Default)]
pub(crate) struct Gallery {
    page: Page,
    layouts: layouts::Samples,
    removals: Removals,
    receipt: Option<gpui::SharedString>,
    controls_scroll: gpui::ScrollHandle,
    reference: Option<Reference>,
    campaign: usize,
    spell_open: bool,
    map: Option<tempfile::TempDir>,
    comparison: kit::comparison::Review,
    sample_versions: splat_content_ui::note_editor::history::Versions,
    pub name: String,
    pub notes: String,
    roll: String,
    pub remember: bool,
    pub sync: bool,
    pub tab: usize,
    pub kind: Option<&'static str>,
    world_type: crate::world::WorldType,
    pub dialog: bool,
    dialog_origin: kit::pane_step::Detour<()>,
    #[cfg(test)]
    pub pressed: Vec<&'static str>,
    /// The picker's rows (`Fights`): how many (40 when `None`), the one a sync removed, and
    /// what the DM picked.
    pub fights: Option<usize>,
    pub gone: Option<u32>,
    pub revision: u64,
    pub fight: Option<u32>,
    pub picked: Option<kit::Pick<u32>>,
    /// The second picker's fight (`Rematch`): its own owner.
    pub rematch: Option<u32>,
}

#[cfg(test)]
thread_local! {
    /// How many rows the gallery's picker asked of its source, and how many searches: a test
    /// counts the work, not the time.
    pub(crate) static FIGHT_ROWS_ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static FIGHT_FINDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The gallery picker's fights: `Fight N`, except that the first two are both `Bridge Ambush`,
/// in two folders, told apart by their files.
struct Fights;

/// A fight's words and file, while another has its words.
fn fight(key: u32) -> (String, Option<String>) {
    match key {
        0 => (
            "Bridge Ambush".to_owned(),
            Some("Encounters/North/Bridge Ambush.md".to_owned()),
        ),
        1 => (
            "Bridge Ambush".to_owned(),
            Some("Encounters/South/Bridge Ambush.md".to_owned()),
        ),
        _ => (format!("Fight {key}"), None),
    }
}

/// The fights that hold the words: every one, or the keys of those that do.
enum FightMatches {
    Every(usize),
    Keys(Vec<u32>),
}

impl<V: Host> kit::PickerSource<V> for Fights {
    type Key = u32;
    type Matches = FightMatches;
    type Revision = u64;

    fn revision(&self, root: &V) -> u64 {
        root.gallery().revision
    }

    /// One pass over the fights for each change of the words: the gallery has no index.
    fn find(&self, root: &V, words: &str) -> FightMatches {
        #[cfg(test)]
        FIGHT_FINDS.with(|finds| finds.set(finds.get() + 1));
        let gallery = root.gallery();
        let count = u32::try_from(gallery.fights.unwrap_or(40)).unwrap_or(u32::MAX);
        if words.is_empty() && gallery.gone.is_none() {
            return FightMatches::Every(count as usize);
        }
        FightMatches::Keys(
            (0..count)
                .filter(|key| Some(*key) != gallery.gone)
                .filter(|key| fight(*key).0.to_lowercase().contains(words))
                .collect(),
        )
    }

    fn count(&self, matches: &FightMatches) -> usize {
        match matches {
            FightMatches::Every(count) => *count,
            FightMatches::Keys(keys) => keys.len(),
        }
    }

    fn ranked(&self, _: &FightMatches) -> bool {
        true
    }

    // Both copies of Bridge Ambush remain visible. For duplicate exact
    // names, Enter waits until the DM chooses the intended folder.
    fn preselect(&self, _: &V, matches: &FightMatches, words: &str, _: bool) -> Option<usize> {
        if let FightMatches::Keys(keys) = matches
            && let [first, second, ..] = keys.as_slice()
            && fight(*first).0.eq_ignore_ascii_case(words)
            && fight(*second).0.eq_ignore_ascii_case(words)
        {
            return None;
        }
        Some(0)
    }

    fn create_detail(&self, _: &V, words: &str) -> Option<kit::picker::Detail> {
        Some(kit::picker::Detail::Path(
            format!("Encounters/{words}.md").into(),
        ))
    }

    fn rows(
        &self,
        _: &V,
        matches: &FightMatches,
        range: std::ops::Range<usize>,
    ) -> Vec<kit::PickerRow<u32>> {
        let keys: Vec<u32> = match matches {
            FightMatches::Every(count) => range
                .filter(|at| at < count)
                .filter_map(|at| u32::try_from(at).ok())
                .collect(),
            FightMatches::Keys(keys) => keys.get(range).unwrap_or_default().to_vec(),
        };
        #[cfg(test)]
        FIGHT_ROWS_ASKED.with(|asked| asked.set(asked.get() + keys.len()));
        keys.into_iter()
            .map(|key| {
                let (words, detail) = fight(key);
                kit::PickerRow {
                    key,
                    words: words.into(),
                    detail: detail.map(|path| kit::picker::Detail::Path(path.into())),
                }
            })
            .collect()
    }

    fn position(&self, _: &V, matches: &FightMatches, key: &u32) -> Option<usize> {
        match matches {
            FightMatches::Every(count) => (((*key) as usize) < *count).then_some(*key as usize),
            FightMatches::Keys(keys) => keys.iter().position(|at| at == key),
        }
    }
}

fn press<V: Host>(
    word: &'static str,
) -> impl Fn(&mut V, &gpui::ClickEvent, &mut Window, &mut Context<V>) {
    move |root, _, _, cx| {
        root.gallery_mut().record(word);
        cx.notify();
    }
}

impl Gallery {
    fn read_spell(&mut self, to: &crate::lookup::card::Destination, cx: &gpui::App) {
        if let Some(crate::lookup::card::Card::Object(facts)) =
            kit::markdown::link_index_of(cx).and_then(|index| index.card(to))
            && let Some(spell) = facts.spell
        {
            let name = gpui::SharedString::from(facts.name);
            self.receipt = Some(name.clone());
            self.reference = Some(Reference {
                name,
                spell,
                reveal: std::cell::Cell::new(true),
            });
        }
    }

    fn record(&mut self, word: &'static str) {
        self.receipt = Some(word.into());
        // The harness records stable event names.
        #[cfg(test)]
        self.pressed.push(match word {
            "Start fight" => "primary",
            "Edit details" => "edit",
            "Remove" => "remove",
            "Rename" => "rename",
            "Roll the bite" => "roll",
            "Skip the bite" => "skip",
            "Undo save Bridge Ambush" => "undo-save",
            "Undo remove Ash" => "undo-ash",
            "Undo remove Rook" => "undo-rook",
            _ => word,
        });
    }
}

/// Use the same kept result and Undo labels as a real footer. Each example
/// starts with a removal, so both Undo keys are available for inspection.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Removed(&'static str);

results::result_scope!(Removed, ());

impl results::Kept for Removed {
    type Owner = Self;
    const ENDS: results::Ends = results::Ends::UNDO_UNTIL_OWNER_CHANGE;

    fn owner(&self) -> Self {
        *self
    }
}

struct Removals(results::Results<Removed, Removed>);

impl Default for Removals {
    fn default() -> Self {
        let mut kept = results::Results::new();
        kept.record(Removed("Ash"));
        kept.record(Removed("Rook"));
        Self(kept)
    }
}

fn undo_pane<V: Host>(
    gallery: &Gallery,
    name: &'static str,
    width: gpui::Pixels,
    word: &'static str,
    cx: &mut Context<V>,
) -> AnyElement {
    let frame = PaneFrame::new();
    let mut messages = Messages::new();
    if let Some(shown) = gallery.removals.0.get(&Removed(name)) {
        messages.kept(shown.outcome(&frame, |removed| {
            Done::named(Verb::Remove, removed.0).undo(()).into()
        }));
    }
    let mut shown = messages.into_plain();
    if name == "Ash"
        && let Some(line) = shown.first_mut()
    {
        line.help = vec!["Its notes stay in the campaign folder.".to_owned()];
    }
    let id = name.to_lowercase();
    let scope = kit::UndoScope::new(gpui::ElementId::Name(format!("g-pane-{id}").into()));
    let lines = kit::messages::lines(
        gpui::ElementId::Name(format!("g-lines-{id}").into()),
        &scope,
        shown,
        kit::messages::handler(cx, move |root, _, _, cx| {
            root.gallery_mut().record(word);
            cx.notify();
        }),
    );
    let pane = kit::Pane::form(gpui::ElementId::Name(format!("g-pane-{id}").into()), &scope)
        .fit()
        .child(kit::button::flush_line([kit::Button::quiet(
            gpui::ElementId::Name(format!("g-in-{id}").into()),
            format!("Edit {name}"),
        )
        .on_click(kit::clicked(cx, move |root| {
            root.gallery_mut().receipt = Some(name.into())
        }))]))
        .messages(lines);
    div()
        .w(width)
        .max_w_full()
        .h(px(150.0))
        .child(pane)
        .into_any_element()
}

/// The tab, the open dialog and all examples share one window and one focus path.
pub(super) fn render<V: Host>(root: &mut V, window: &mut Window, cx: &mut Context<V>) -> gpui::Div {
    let page = root.page_focus().clone();
    let gallery = root.gallery_mut();
    gallery
        .dialog_origin
        .show((), gallery.dialog, &page, window, cx);
    let width = root.room(window, cx);
    let gallery = root.gallery();
    let tabs = kit::Segmented::new(
        "g-pages",
        ["Controls", "List and editor", "Sample settings"],
        gallery.page as usize,
    )
    .on_select(kit::on_edit(cx, |root, page: &usize| {
        root.gallery_mut().page = [Page::Controls, Page::Editor, Page::Settings][*page];
    }));
    let mut actions = vec![tabs.into()];
    if gallery.page == Page::Controls {
        actions.push(
            kit::Button::secondary("g-open-dialog", "Open dialog")
                .on_click(kit::clicked(cx, |root| root.gallery_mut().dialog = true))
                .into(),
        );
    }
    let header = kit::page_header("Kit gallery", Some("Sample data only".into()), actions);
    let content = match gallery.page {
        Page::Controls => controls(gallery, window, cx),
        Page::Editor => layouts::editor(root, width, window, cx),
        Page::Settings => layouts::settings(gallery, width, cx),
    };
    kit::tabs::scope(v_flex().size_full(), "g-pages")
        .on_action(cx.listener(|root, _: &super::Save, window, cx| {
            if !kit::layer::raised_drawn(window, cx) {
                let gallery = root.gallery_mut();
                match gallery.page {
                    Page::Controls => gallery.receipt = Some("Save".into()),
                    Page::Settings => gallery.layouts.save(),
                    Page::Editor => {}
                }
                cx.notify();
            }
        }))
        .child(header)
        .child(div().flex_1().min_h_0().child(content))
}

/// An original map for the gallery and the viewer layout test. The small label reads FORD.
pub(crate) fn ford() -> Option<tempfile::TempDir> {
    let folder = tempfile::tempdir().ok()?;
    let mut map = image::RgbImage::from_fn(3200, 1800, |x, y| {
        image::Rgb(
            if y.abs_diff((900. + 42. * (x as f32 / 90.).sin()) as u32) < 36 {
                [92u8, 153, 171]
            } else if x.abs_diff(1590 + y / 12) < 9 {
                [163, 107, 64]
            } else if x % 120 < 2 || y % 120 < 2 {
                [184, 173, 132]
            } else {
                [225, 213, 171]
            },
        )
    });
    for (y, row) in [
        "####  ##  ###  ### ",
        "#    #  # #  # #  #",
        "###  #  # ###  #  #",
        "#    #  # # #  #  #",
        "#     ##  #  # ### ",
    ]
    .iter()
    .enumerate()
    {
        for (x, byte) in row.bytes().enumerate() {
            if byte == b'#' {
                for i in 0..4 {
                    for j in 0..4 {
                        map.put_pixel(
                            1550 + x as u32 * 4 + i,
                            810 + y as u32 * 4 + j,
                            image::Rgb([41, 34, 25]),
                        );
                    }
                }
            }
        }
    }
    map.save(folder.path().join("Ford.png")).ok()?;
    Some(folder)
}

fn controls<V: Host>(gallery: &Gallery, window: &mut Window, cx: &mut Context<V>) -> AnyElement {
    let c = colors();
    let row = || wrapping_row().gap(theme::S);
    let show =
        |label: &'static str| move |root: &mut V| root.gallery_mut().receipt = Some(label.into());
    let buttons = kit::button::inline_line([
        kit::Button::primary("g-primary", "Start fight")
            .on_click(cx.listener(press("Start fight"))),
        kit::Button::secondary("g-secondary", "Edit details")
            .icon(icons::EDIT)
            .on_click(kit::clicked(cx, show("Edit details"))),
        kit::Button::quiet("g-quiet", "Reload from disk")
            .icon(icons::REFRESH)
            .on_click(kit::clicked(cx, show("Reload from disk"))),
        kit::Button::row_add("g-add").on_click(kit::clicked(cx, show("Add"))),
        kit::Button::destructive("g-destructive", "Remove")
            .on_click(kit::clicked(cx, show("Remove"))),
        kit::Button::secondary("g-key", "Save")
            .key("Ctrl+S")
            .on_click(kit::clicked(cx, show("Save"))),
        kit::Button::primary("g-blocked", "Connect")
            .blocked(Some("Paste your sign-in cookie first."))
            .on_click(cx.listener(press("Connect"))),
    ])
    .child(
        kit::MenuButton::more("g-actions", "g-more", "this example")
            .item(kit::MenuItem::new("Edit details").on_click(cx.listener(press("Edit details"))))
            .item(
                kit::MenuItem::new("Remove")
                    .removal()
                    .on_click(cx.listener(press("Remove"))),
            ),
    );
    // A long drop-down demonstrates the scroll lane and the focused choice after a wheel turn.
    const KINDS: [(&str, &str); 13] = [
        ("Creature", "A monster or ally"),
        ("Spell", "A magical effect"),
        ("Item", "Equipment or treasure"),
        ("Condition", "An effect on a creature"),
        ("Action", "A move during a turn"),
        ("Feat", "A special talent"),
        ("Background", "Life before adventuring"),
        ("Class", "A character’s calling"),
        ("Species", "A character’s ancestry"),
        ("NPC", "Someone in the world"),
        ("Location", "A place to visit"),
        ("Organization", "A group in the world"),
        ("Storyline", "A thread to follow"),
    ];
    let fields = row()
        .items_start()
        .child(
            div().w(px(280.0)).child(
                kit::TextField::new("g-name", gallery.name.clone())
                    .name("Name")
                    .placeholder(gallery.kind.unwrap_or("Choose a kind"))
                    .on_change(kit::on_edit(cx, |root, words: &str| {
                        root.gallery_mut().name = words.to_owned();
                    }))
                    .suggestion_field(
                        "Name",
                        match gallery.kind {
                            Some("Spell") => vec!["Light".into()],
                            Some("Item") => vec!["Lantern".into()],
                            _ => vec!["Lantern fish".into()],
                        },
                        None,
                    ),
            ),
        )
        .child(
            div().w(px(280.0)).child(kit::field(
                "Notes",
                None,
                Some("The note could not be saved.".into()),
                kit::TextEditor::new("g-notes", gallery.notes.clone())
                    .name("Notes")
                    .rows(3)
                    .on_change(kit::on_edit(cx, |root, value: &str| {
                        root.gallery_mut().notes = value.to_owned()
                    })),
            )),
        )
        .child(
            div().w(px(220.0)).child(kit::field(
                "Kind",
                None,
                None,
                kit::Dropdown::new("g-kind", "Kind", KINDS.map(|(kind, _)| kind), gallery.kind)
                    .placeholder("Choose a kind")
                    .compact_choices(px(220.), KINDS.map(|(_, detail)| detail.to_owned()))
                    .on_select(kit::on_edit(cx, |root, kind: &&str| {
                        root.gallery_mut().kind = Some(*kind);
                    })),
            )),
        );
    let fights = div().w(px(240.0)).child(kit::field(
        "Fight",
        None,
        None,
        kit::Picker::new("g-picker", "Fight", Fights, cx)
            .chosen(
                gallery
                    .fight
                    .map_or_else(|| "No fight".to_owned(), |key| fight(key).0),
                gallery.fight,
            )
            .search_name("Find a fight")
            .clear("No fight")
            .create("Create")
            .create_alternate("Create a rematch", |root, words, _, _| {
                root.gallery_mut().picked =
                    Some(kit::Pick::Create(format!("Rematch of {}", words.trim())));
            })
            .on_pick(|root, pick, _, cx| {
                // A pick the act refuses: the picker stays open and says why.
                if pick == kit::Pick::Row(7) {
                    return kit::Answer::Refused("Fight 7 is in use. Pick another.".into());
                }
                {
                    let gallery = root.gallery_mut();
                    gallery.fight = match &pick {
                        kit::Pick::Row(key) => Some(*key),
                        _ => None,
                    };
                    gallery.picked = Some(pick);
                }
                cx.notify();
                kit::Answer::Took
            }),
    ));
    let rematch = div().w(px(240.0)).child(kit::field(
        "Rematch",
        None,
        None,
        {
            let picker = kit::Picker::new("g-picker-rematch", "Rematch", Fights, cx);
            match gallery.rematch {
                Some(key) => picker.chosen(fight(key).0, Some(key)),
                None => picker.placeholder("Choose a rematch"),
            }
        }
        .search_name("Find a rematch")
        .initial_search(match &gallery.picked {
            Some(kit::Pick::Create(words)) => words.clone(),
            _ => String::new(),
        })
        .clear("No rematch")
        .on_pick(|root, pick, _, cx| {
            root.gallery_mut().rematch = match pick {
                kit::Pick::Row(key) => Some(key),
                _ => None,
            };
            cx.notify();
            kit::Answer::Took
        }),
    ));
    let fields = fields.child(fights).child(rematch);
    let choices = row()
        .child(kit::world_type::with_source(
            "g-note-types",
            kit::world_type::Action::Choose("Note type"),
            |_: &V| None,
            window,
            cx,
            |root, kind, _, _| {
                root.gallery_mut().world_type = kind;
                kit::Answer::Took
            },
        ))
        .when(!gallery.world_type.is_none(), |row| {
            row.child(kit::secondary_text(crate::world::type_label(
                &gallery.world_type,
            )))
        })
        .child(
            kit::tabs::scope(div(), "g-tabs").child(
                kit::Segmented::new(
                    "g-tabs",
                    ["Packages", "Rules and runs", "Link and folder"],
                    gallery.tab,
                )
                .on_select(kit::on_edit(cx, |root, index: &usize| {
                    root.gallery_mut().tab = *index;
                })),
            ),
        )
        .child(
            kit::Checkbox::new("g-remember", "Remember my sign-in", gallery.remember).on_click(
                kit::clicked(cx, |root| {
                    let gallery = root.gallery_mut();
                    gallery.remember = !gallery.remember;
                }),
            ),
        )
        .child(
            kit::Switch::new("g-sync", "Combat sync", gallery.sync).on_click(kit::clicked(
                cx,
                |root| {
                    let gallery = root.gallery_mut();
                    gallery.sync = !gallery.sync;
                },
            )),
        )
        .child({
            let entity = cx.weak_entity();
            kit::note_outline::button("g-outline", "g-sections", 2).items_when_open(move || {
                let headings =
                    splat_content_ui::note_draft::headings::headings("## Ford\n\n## Ford");
                kit::note_outline::choices(&headings, move |at, _, cx| {
                    let _ = entity.update(cx, |root, cx| {
                        root.gallery_mut().record(if at == 0 {
                            "First ford"
                        } else {
                            "Second ford"
                        });
                        cx.notify();
                    });
                })
            })
        })
        .child(
            kit::MenuButton::new(
                "g-menu",
                kit::Button::quiet("g-menu-button", "Packages").icon(icons::DOWN),
            )
            .item(
                kit::MenuItem::new("Rename")
                    .icon(icons::EDIT)
                    .key("F2")
                    .on_click(cx.listener(press("Rename"))),
            )
            .item(kit::key_list::move_at_edge(true, true))
            .item(
                kit::MenuItem::new("Remove")
                    .removal()
                    .on_click(cx.listener(press("Remove"))),
            ),
        )
        .child({
            // A menu that opens from code (a row's right-click or Shift+F10): `LayerMenu`.
            let id = gpui::ElementId::Name("g-layer-menu".into());
            let opener = id.clone();
            let context = id.clone();
            let open = kit::menu::is_open(&id, window, cx);
            v_flex()
                .on_mouse_down(gpui::MouseButton::Right, move |_, window, cx| {
                    kit::menu::open_popup(context.clone(), window, cx);
                })
                .child(kit::button::flush_line([kit::Button::quiet(
                    "g-layer-open",
                    "Row actions",
                )
                .on_click(move |_, window, cx| {
                    kit::menu::open_popup(opener.clone(), window, cx)
                })]))
                .when(open, |column| {
                    let actions = kit::LayerMenu::new(id)
                        .top(kit::secondary_text("Bite against the goblin"))
                        .item(
                            kit::MenuItem::keyed("row-1:roll", "Roll the bite")
                                .heading_before("Roll")
                                .on_click(cx.listener(press("Roll the bite"))),
                        )
                        .item(
                            kit::MenuItem::keyed("row-1:skip", "Skip the bite")
                                .on_click(cx.listener(press("Skip the bite"))),
                        );
                    column.child(div().relative().child(actions.at(Default::default())))
                })
        });
    let saved = kit::UndoScope::new("g-saved");
    let undo_save = kit::on_act(cx, |root| {
        root.gallery_mut().record("Undo save Bridge Ambush");
    });
    let warning = kit::Status::new(icons::WARN, "Session folder not found", c.result.warning);
    let revision = gallery.sample_versions.revision();
    let compare = gallery.comparison.action(1, revision);
    let disk = "Ira\nBridge\nThe river runs past the tower and the houses by the old gate.\nDusk";
    let messages = saved
        .column()
        .gap(theme::S)
        .child(
            kit::Message::new(kit::Tone::Success, "Saved “Bridge Ambush”.").action(kit::Undo::new(
                &saved,
                None,
                kit::Button::quiet("g-undo", "Undo").name("Undo save Bridge Ambush"),
                undo_save,
            )),
        )
        .child(
            kit::Message::new(
                kit::Tone::Warning,
                "D&D Beyond has not confirmed changes to Mira.",
            )
            // Give the unsafe choice first to exercise the kit's reading order.
            .action(
                kit::Button::destructive("g-lose", "Close and lose changes")
                    .on_click(kit::clicked(cx, show("Close and lose changes"))),
            )
            .action(
                kit::Button::secondary("g-keep", "Keep running")
                    .on_click(kit::clicked(cx, show("Keep running"))),
            ),
        )
        .child(kit::Message::new(
            kit::Tone::Error,
            "The timeline could not be read.",
        ))
        .child(
            kit::Message::new(kit::Tone::Info, "Sync is off.")
                .small()
                .dismiss(
                    kit::IconButton::new(
                        "g-dismiss",
                        icons::CLOSE,
                        crate::design::outcome::DISMISS_NAME,
                    )
                    .on_click(kit::clicked(cx, show(crate::design::outcome::DISMISS_NAME))),
                ),
        )
        .child(kit::button::line([compare.button("g-compare").on_click(
            kit::clicked(cx, move |root| {
                root.gallery_mut().comparison =
                    compare.apply(1, revision, "Mira\nBridge\nThe river runs past the tower and the houses by the old gate.\nDawn".into(), disk);
            }),
        )]))
        .children(gallery.comparison.shown(1).map(|review| {
            div().h(review.max_height).child(kit::DraftComparison::new(
                "g-comparison",
                review.draft.clone(),
                disk,
            ))
        }))
        .child(
            row()
                .child(kit::secondary_text("HP"))
                .child(kit::hp::readout(Some(30), Some(30), Type::Small))
                .child(kit::hp::readout(Some(12), Some(30), Type::Small)),
        )
        // A wrapped destructive choice still starts at the message text.
        .child(
            div().w(px(320.0)).child(
                kit::Message::new(kit::Tone::Warning, "Mira has unsaved changes.")
                    .action(
                        kit::Button::secondary("g-narrow-keep", "Keep editing")
                            .on_click(kit::clicked(cx, show("Keep editing"))),
                    )
                    .action(
                        kit::Button::destructive("g-narrow-lose", "Close and discard changes")
                            .on_click(kit::clicked(cx, show("Close and discard changes"))),
                    ),
            ),
        )
        // A narrow conflict wraps the choices to the text edge.
        .child(
            div().w(px(320.0)).child(
                kit::Message::new(kit::Tone::Warning, "Mira changed on disk.")
                    .copy_draft("g-narrow-copy", "Mira stays in the village.")
                    .draft_choices(
                        ("g-overwrite", crate::design::OVERWRITE_DRAFT),
                        ("g-reload", crate::design::RELOAD_DRAFT),
                        kit::outcome::DraftRisk::Write,
                        kit::on_edit(cx, |root, choice| {
                            root.gallery_mut().record(match choice {
                                crate::design::DraftChoice::Keep => crate::design::OVERWRITE_DRAFT,
                                crate::design::DraftChoice::Discard => crate::design::RELOAD_DRAFT,
                            });
                        }),
                    ),
            ),
        )
        .child(
            row()
                .child(kit::status(&kit::Status::new(
                    icons::DRAFT,
                    "Library draft",
                    c.document.unsaved,
                )))
                .child(
                    div().w(warning.link_width(window)).child(
                        kit::status_link("g-status", warning)
                            .on_click(kit::clicked(cx, show("Session folder"))),
                    ),
                ),
        );
    let spell_id = gpui::ElementId::from("g-spell");
    let spell_name = "Globe of Invulnerability";
    let display = std::sync::Arc::new(crate::library::reader::SpellDisplay {
        printed_level: None,
        facts: vec![
            ("Level".into(), "6".into()),
            ("School".into(), "Abjuration".into()),
            ("Casting time".into(), "Action".into()),
            ("Range".into(), "Self".into()),
            ("Concentration".into(), "Yes".into()),
        ],
        description: "A barrier blocks lower-level spells.".into(),
    });
    let spell = kit::action_tile::spell(
        spell_id,
        crate::rolls::plain::spell_tile(
            spell_name,
            "Self · Action · Concentration",
            display.clone(),
        ),
        gallery.spell_open,
        kit::clicked(cx, |root| {
            let sample = root.gallery_mut();
            sample.spell_open = !sample.spell_open;
        }),
        None,
    );
    let dagger = splat::content::dice_text::RollLink::d20(
        splat::content::dice_text::D20::Attack,
        5,
        "Dagger",
    );
    let prestidigitation =
        kit::markdown::link_index_of(cx).map(|index| index.bold_name("Prestidigitation"));
    let lists = div()
        .w(px(200.0))
        .flex_none()
        .flex()
        .flex_col()
        .child(kit::text::group_label("Campaigns", 3))
        .child(
            kit::two_line_row(
                "g-row-1",
                "The Emberfall Marches",
                "Linked to D&D Beyond",
                gallery.campaign == 0,
            )
            .on_click(kit::clicked(cx, |root| root.gallery_mut().campaign = 0)),
        )
        .child(
            kit::two_line_row(
                "g-row-2",
                "Quiet Harbor",
                "Not linked",
                gallery.campaign == 1,
            )
            .on_click(kit::clicked(cx, |root| root.gallery_mut().campaign = 1)),
        )
        .child(
            kit::Row::new("g-row-3", "Hollow Keep")
                .selected(gallery.campaign == 2)
                .child(kit::body_text("Hollow Keep"))
                .on_click(kit::clicked(cx, |root| root.gallery_mut().campaign = 2)),
        )
        .child(
            kit::h_flex()
                .gap(theme::S)
                .mt(L)
                .child(kit::tooltip::on_focus(
                    div().id("g-strength-label").min_h(theme::MIN_TARGET).child(kit::body_text("Strength")),
                    ("g-strength-label".into(), None),
                    kit::focus::Ring::Border,
                    "Strength measures physical power.",
                    "Strength hint",
                    window,
                    cx,
                ))
                .child(
                    kit::RollNumber::new(
                        "g-strength",
                        "+3",
                        Type::Numeral,
                        splat::content::dice_text::RollLink::d20(
                            splat::content::dice_text::D20::Check,
                            3,
                            "Strength",
                        ),
                        crate::rolls::RollSource::text("Scout"),
                    )
                    .score("16"),
                ),
        )
        .child(kit::roll_link::button(
            kit::Button::secondary("g-attack", "Dagger +5").hint(crate::rolls::hint(&dagger)),
            crate::rolls::Ask {
                intent: crate::rolls::Intent::Number,
                ..crate::rolls::Ask::action(
                    None,
                    &crate::rolls::RollSource::text("Scout"),
                    dagger,
                    None,
                )
            },
            false,
        ))
        .child(kit::text::stat_heading("Spellcasting").mt(L).mb(theme::XS))
        .child(kit::text(Type::Heading, c.text, "Level 6").mb(theme::XS))
        .child(spell)
        .when(gallery.spell_open, |column| {
            column.child(
                kit::action_tile::spell_reader(
                    "g-spell-reader",
                    kit::action_tile::spell_heading(spell_name, "Level 6").child(
                        kit::Link::new("g-close-spell", "Close").small()
                            .on_click(kit::clicked(cx, |root| root.gallery_mut().spell_open = false)),
                    ),
                    kit::spell::compact(
                        "g-spell-description",
                        &display,
                        kit::spell::Mode::Reference,
                    ),
                )
                .max_h(L * 6.),
            )
        })
        .child(
            kit::Link::object(
                "g-spell-card",
                "Prestidigitation",
                prestidigitation.clone(),
            )
            .on_click(cx.listener(move |root, _, _, cx| {
                if let Some(to) = &prestidigitation {
                    root.gallery_mut().read_spell(to, cx);
                    cx.notify();
                }
            })),
        )
        .children(gallery.reference.as_ref().map(|reference| {
            kit::action_tile::spell_reader(
                reference.name.clone(),
                kit::action_tile::spell_heading(reference.name.clone(), "Spell"),
                kit::spell::compact(
                    "g-reference-text",
                    &reference.spell,
                    kit::spell::Mode::Reference,
                ),
            )
            .max_h(theme::XL * 8.)
            .children(reference.reveal.replace(false).then(|| kit::reveal::reveal(kit::reveal::Align::Least)))
        }))
        .child(kit::secondary_text(
            "Tab to preview the spell. Press the name to read. Page Down scrolls the card. Escape closes it.",
        ));
    let repair = cx.weak_entity();
    let markdown = div().w(px(420.0)).max_w_full().child(kit::markdown(
        "g-markdown",
        "## Ash Exposure\n\nA creature **without** a mask makes a *DC 12* save in ash from [the spell\nFireball](splat-note:Fireball).\n\n- On failure gain one level of exhaustion\n- It lasts `1d4` hours\n\n| Level | Effect |\n|---|---|\n| 1 | Exhaustion gives −2 to d20 tests |\n\nSee [Old Ford](splat-missing:Ford).\n",
    ).read_note().jump_in(&gallery.controls_scroll).on_note(cx.listener(|root, to, _, cx| {
        root.gallery_mut().read_spell(to, cx);
        cx.notify();
    })).on_missing_link(move |_, _, cx| {
        let _ = repair.update(cx, |root, cx| {
            root.gallery_mut().receipt = Some("Create a note or choose an existing one".into());
            cx.notify();
        });
    })).children(gallery.map.as_ref().map(|folder| kit::markdown::image_preview(
        "g-map".into(), folder.path().join("Ford.png"), "The ford".into(), theme::XXL * 3.,
    )));
    let preview = div().w(px(276.)).max_w_full().child(kit::markdown::card(
        "## Crossing\n\nFollow the ferry upstream to **Ash Bank** before the tide turns.\n\nAsk the boatman who paid.",
        px(276.), theme::XL * 3., &mut Default::default(), window,
    ));
    // A footer line's Undo: under its help it starts its line at the text; with no help it
    // follows the words. Each is in a pane of its own, with a button in its body: Ctrl+Z
    // presses the newest Undo of the pane that has the keyboard (`kit::undo_key`).
    let ash_pane = undo_pane(gallery, "Ash", px(320.0), "Undo remove Ash", cx);
    let rook_pane = undo_pane(gallery, "Rook", px(420.0), "Undo remove Rook", cx);
    let submit = |root: &mut V| {
        let gallery = root.gallery_mut();
        gallery.receipt = Some(kit::field::roll_label(&gallery.roll, "Roll").into());
        gallery.roll.clear();
    };
    let entity = cx.weak_entity();
    let roll = row()
        .child(
            kit::Button::quiet("g-roll", kit::field::roll_label(&gallery.roll, "Roll"))
                .on_click(kit::clicked(cx, submit)),
        )
        .child(
            kit::field::roll("g-roll-field", gallery.roll.clone(), "encounters")
                .on_change(kit::on_edit(cx, |root, words: &str| {
                    root.gallery_mut().roll = words.to_owned()
                }))
                .on_enter(move |_, cx| {
                    let _ = entity.update(cx, |root, cx| {
                        submit(root);
                        cx.notify();
                    });
                }),
        );
    let mut page = v_flex()
        .gap(L)
        .child(fields)
        .child(choices)
        .child(
            flex_row()
                .gap(theme::XL)
                .child(v_flex().gap(theme::S).child(messages).child(ash_pane))
                .child(lists)
                .child(
                    v_flex()
                        .min_w_0()
                        .gap(L)
                        .child(markdown)
                        .child(rook_pane)
                        .child(preview)
                        .child(roll),
                ),
        )
        .child(kit::empty_state(
            icons::CAMPAIGN,
            "Nothing planned yet",
            "Plan a fight to see it here.",
            Some(
                kit::Button::secondary("g-plan", "Plan a fight")
                    .on_click(kit::clicked(cx, show("Plan a fight"))),
            ),
        ));
    if gallery.dialog {
        let close = cx.listener(|root, _, _, cx| {
            root.gallery_mut().dialog = false;
            cx.notify();
        });
        page = page.child(
            kit::Dialog::new("g-dialog", "Unsaved changes")
                .child(kit::body_text(
                    "“Ash Exposure” in the Ashen Marches package has unsaved changes.",
                ))
                .action(
                    kit::Button::destructive("g-discard", "Close and lose changes").on_click(
                        kit::clicked(cx, |root| {
                            root.gallery_mut().dialog = false;
                            root.gallery_mut().receipt = Some("Discard".into());
                        }),
                    ),
                )
                .action(kit::Button::secondary("g-keep-editing", "Keep editing").on_click(close))
                .action(
                    kit::Button::primary("g-save", "Save and close").on_click(kit::clicked(
                        cx,
                        |root| {
                            root.gallery_mut().dialog = false;
                            root.gallery_mut().receipt = Some("Save and close".into());
                        },
                    )),
                )
                .on_escape(kit::on_act(cx, |root| root.gallery_mut().dialog = false))
                .present(window, cx),
        );
    }
    let feedback = gallery.receipt.as_ref().map_or_else(
        || "Try an action to see its name here.".to_owned(),
        |label| format!("Last action · {label}"),
    );
    // Keep the actions and feedback visible when trying a dialog or a picker
    // after scrolling down to the other examples.
    v_flex()
        .size_full()
        .relative()
        .child(kit::layer::scroll_room_start(px(0.)))
        .child(buttons.flex_none().pb(L))
        .child(kit::layer::room_end())
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(kit::scroll::scroll_column_with(
                    "g-scroll",
                    &gallery.controls_scroll,
                    page,
                )),
        )
        .child(kit::secondary_text(feedback).pt(theme::S))
        .into_any_element()
}
