//! The kit gallery (tests only): every kit part on one page, over the shell, so a screenshot shows
//! page agents how each looks and the tests can drive the parts that keep state (a text field, a
//! menu, a dialog). `Shell::update(|root, ..| root.gallery = Some(Gallery::default()))` shows it.
use super::{SplatRoot, icons, kit, theme};
use crate::design::outcome::plain::PlainLine;
use gpui::prelude::FluentBuilder;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div, px};
use theme::{L, Type, colors};

/// What the gallery's parts edit.
#[derive(Default)]
pub(crate) struct Gallery {
    pub name: String,
    pub notes: String,
    pub remember: bool,
    pub sync: bool,
    pub tab: usize,
    pub kind: Option<usize>,
    pub dialog: bool,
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

impl kit::PickerSource<SplatRoot> for Fights {
    type Key = u32;
    type Matches = FightMatches;
    type Revision = u64;

    fn revision(&self, root: &SplatRoot) -> u64 {
        root.gallery.as_ref().map_or(0, |gallery| gallery.revision)
    }

    /// One pass over the fights for each change of the words: the gallery has no index.
    fn find(&self, root: &SplatRoot, words: &str) -> FightMatches {
        FIGHT_FINDS.with(|finds| finds.set(finds.get() + 1));
        let Some(gallery) = &root.gallery else {
            return FightMatches::Keys(Vec::new());
        };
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

    fn rows(
        &self,
        _: &SplatRoot,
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

    fn position(&self, _: &SplatRoot, matches: &FightMatches, key: &u32) -> Option<usize> {
        match matches {
            FightMatches::Every(count) => (((*key) as usize) < *count).then_some(*key as usize),
            FightMatches::Keys(keys) => keys.iter().position(|at| at == key),
        }
    }
}

fn press(
    word: &'static str,
) -> impl Fn(&mut SplatRoot, &gpui::ClickEvent, &mut Window, &mut Context<SplatRoot>) {
    move |root, _, _, cx| {
        if let Some(gallery) = &mut root.gallery {
            gallery.pressed.push(word);
        }
        cx.notify();
    }
}

/// Orders of the gallery's kept lines: later than any a test's results are issued.
const GALLERY_ORDERS: u64 = u64::MAX / 2;

/// A pane `name`, `width` wide, with a button in its body and `line` in its footer, whose Undo's press is
/// `word` in `pressed`.
fn undo_pane(
    name: &'static str,
    width: gpui::Pixels,
    line: PlainLine<()>,
    word: &'static str,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let scope = kit::UndoScope::new(gpui::ElementId::Name(format!("g-pane-{name}").into()));
    let lines = kit::messages::lines(
        gpui::ElementId::Name(format!("g-lines-{name}").into()),
        &scope,
        vec![line],
        cx.listener(move |root, pressed: &kit::messages::Pressed<()>, _, cx| {
            if pressed.take().is_some()
                && let Some(gallery) = &mut root.gallery
            {
                gallery.pressed.push(word);
            }
            cx.notify();
        }),
    );
    let mut pane = kit::Pane::new(gpui::ElementId::Name(format!("g-pane-{name}").into()))
        .flush()
        .scope(&scope)
        .child(kit::Button::quiet(
            gpui::ElementId::Name(format!("g-in-{name}").into()),
            format!("Edit {name}"),
        ));
    for line in lines {
        pane = pane.footer(line);
    }
    div().w(width).h(px(150.0)).child(pane).into_any_element()
}

/// Draw the gallery.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(gallery) = &root.gallery else {
        return div().into_any_element();
    };
    let c = colors();
    let row = || {
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(theme::S)
    };
    let buttons = row()
        .child(
            kit::Button::primary("g-primary", "Start fight")
                .on_click(cx.listener(press("primary"))),
        )
        .child(kit::Button::secondary("g-secondary", "Edit details").icon(icons::EDIT))
        .child(kit::Button::quiet("g-quiet", "Reload from disk").icon(icons::REFRESH))
        .child(kit::Button::destructive("g-destructive", "Remove"))
        .child(kit::Button::secondary("g-key", "Save").key("Ctrl+S"))
        .child(
            kit::Button::primary("g-blocked", "Connect")
                .blocked(Some("Paste your sign-in cookie first.")),
        )
        .child(kit::IconButton::new(
            "g-more",
            icons::EXPAND,
            "More actions",
        ));
    let fields = row()
        .child(
            div().w(px(280.0)).child(kit::field(
                "Campaign name",
                Some("The name shows in the rail.".into()),
                None,
                kit::TextField::new("g-name", gallery.name.clone())
                    .placeholder("Campaign name")
                    .on_change(cx.listener(|root, words: &str, _, cx| {
                        if let Some(gallery) = &mut root.gallery {
                            gallery.name = words.to_owned();
                        }
                        cx.notify();
                    })),
            )),
        )
        .child(div().w(px(280.0)).child(kit::field(
            "Notes",
            None,
            Some("The note could not be saved.".into()),
            kit::TextEditor::new("g-notes", gallery.notes.clone()).rows(3),
        )))
        .child(
            div().w(px(220.0)).child(kit::field(
                "Kind",
                None,
                None,
                kit::Dropdown::new(
                    "g-kind",
                    "Kind",
                    ["Creature", "Spell", "Item"],
                    gallery.kind,
                )
                .placeholder("Choose a kind")
                .on_select(cx.listener(|root, index: &usize, _, cx| {
                    if let Some(gallery) = &mut root.gallery {
                        gallery.kind = Some(*index);
                    }
                    cx.notify();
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
            .on_pick(|root, pick, _, cx| {
                // A pick the act refuses: the picker stays open and says why.
                if pick == kit::Pick::Row(7) {
                    return kit::Answer::Refused("Fight 7 is in use. Pick another.".into());
                }
                if let Some(gallery) = &mut root.gallery {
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
        kit::Picker::new("g-picker-rematch", "Rematch", Fights, cx)
            .chosen(
                gallery
                    .rematch
                    .map_or_else(|| "No rematch".to_owned(), |key| fight(key).0),
                gallery.rematch,
            )
            .search_name("Find a rematch")
            .clear("No rematch")
            .on_pick(|root, pick, _, cx| {
                if let Some(gallery) = &mut root.gallery {
                    gallery.rematch = match pick {
                        kit::Pick::Row(key) => Some(key),
                        _ => None,
                    };
                }
                cx.notify();
                kit::Answer::Took
            }),
    ));
    let fields = fields.child(fights).child(rematch);
    let choices = row()
        .child(
            kit::tabs::scope(div(), "g-tabs").child(
                kit::Segmented::new(
                    "g-tabs",
                    ["Packages", "Rules and runs", "Link and folder"],
                    gallery.tab,
                )
                .on_select(cx.listener(|root, index: &usize, _, cx| {
                    if let Some(gallery) = &mut root.gallery {
                        gallery.tab = *index;
                    }
                    cx.notify();
                })),
            ),
        )
        .child(
            kit::Checkbox::new("g-remember", "Remember my sign-in", gallery.remember).on_click(
                cx.listener(|root, _, _, cx| {
                    if let Some(gallery) = &mut root.gallery {
                        gallery.remember = !gallery.remember;
                    }
                    cx.notify();
                }),
            ),
        )
        .child(
            kit::Switch::new("g-sync", "Combat sync", gallery.sync).on_click(cx.listener(
                |root, _, _, cx| {
                    if let Some(gallery) = &mut root.gallery {
                        gallery.sync = !gallery.sync;
                    }
                    cx.notify();
                },
            )),
        )
        .child(
            kit::MenuButton::new(
                "g-menu",
                kit::Button::quiet("g-menu-button", "Packages").icon(icons::DOWN),
            )
            .item(
                kit::MenuItem::new("Rename")
                    .icon(icons::EDIT)
                    .key("F2")
                    .on_click(cx.listener(press("rename"))),
            )
            .item(kit::MenuItem::new("Move up").blocked(Some("Already first.")))
            .item(
                kit::MenuItem::new("Remove")
                    .icon(icons::REMOVE)
                    .destructive()
                    .on_click(cx.listener(press("remove"))),
            ),
        )
        .child({
            // A menu that opens from code (a row's right-click or Shift+F10): `LayerMenu`.
            let id = gpui::ElementId::Name("g-layer-menu".into());
            let opener = id.clone();
            let open = kit::menu::is_open(&id, window, cx);
            div()
                .flex()
                .flex_col()
                .child(kit::Button::quiet("g-layer-open", "Row actions").on_click(
                    move |_, window, cx| kit::menu::open_popup(opener.clone(), window, cx),
                ))
                .when(open, |column| {
                    column.child(
                        kit::LayerMenu::new(id)
                            .top(kit::text(Type::Small, c.muted, "Bite against the goblin"))
                            .item(
                                kit::MenuItem::keyed("row-1:roll", "Roll the bite")
                                    .heading_before("Roll")
                                    .on_click(cx.listener(press("roll"))),
                            )
                            .item(
                                kit::MenuItem::keyed("row-1:skip", "Skip the bite")
                                    .on_click(cx.listener(press("skip"))),
                            ),
                    )
                })
        });
    let messages = div()
        .flex()
        .flex_col()
        .gap(theme::S)
        .child(
            kit::Message::new(kit::Tone::Success, "Saved “Bridge Ambush”.")
                .action(kit::Button::quiet("g-undo", "Undo")),
        )
        .child(
            kit::Message::new(
                kit::Tone::Warning,
                "D&D Beyond has not confirmed changes to Mira.",
            )
            .action(kit::Button::secondary("g-keep", "Keep running"))
            .destructive(kit::Button::destructive("g-lose", "Close and lose changes")),
        )
        .child(kit::Message::new(
            kit::Tone::Error,
            "The timeline could not be read.",
        ))
        .child(kit::Message::new(kit::Tone::Info, "Sync is off.").small())
        // Too narrow for both choices on one line: the one that loses data wraps to the text.
        .child(
            div().w(px(320.0)).child(
                kit::Message::new(kit::Tone::Warning, "Mira changed on disk.")
                    .action(kit::Button::secondary("g-narrow-keep", "Keep my draft"))
                    .destructive(kit::Button::destructive(
                        "g-narrow-lose",
                        "Reload and lose my draft",
                    )),
            ),
        )
        .child(
            row()
                .child(kit::status(&kit::Status::new(
                    icons::DRAFT,
                    "Library draft",
                    c.document.unsaved,
                )))
                .child(kit::status_link(
                    "g-status",
                    kit::Status::new(icons::WARN, "Session folder not found", c.result.warning),
                )),
        );
    let lists = div()
        .w(px(320.0))
        .flex()
        .flex_col()
        .child(kit::label("Campaigns", 3))
        .child(kit::two_line_row(
            "g-row-1",
            "The Emberfall Marches",
            "Linked to D&D Beyond",
            true,
        ))
        .child(kit::two_line_row(
            "g-row-2",
            "Quiet Harbor",
            "Not linked",
            false,
        ))
        .child(kit::Row::new("g-row-3", "Hollow Keep").child(kit::text(
            Type::Body,
            c.text,
            "Hollow Keep",
        )));
    let markdown = div().w(px(420.0)).child(kit::markdown(
        "g-markdown",
        "## Ash Exposure\n\nA creature **without** a face covering makes a *DC 12* save, or gains [Exhaustion](exhaustion.md).\n\n- one level\n- `1d4` hours\n\n| Level | Effect |\n|---|---|\n| 1 | −2 to d20 tests |\n",
    ));
    // A footer line's Undo: under its help it starts its line at the text; with no help it
    // follows the words. Each is in a pane of its own, with a button in its body: Ctrl+Z
    // presses the newest Undo of the pane that has the keyboard (`kit::undo_key`).
    let ash_pane = undo_pane(
        "ash",
        px(320.0),
        {
            let mut helped =
                PlainLine::for_test_undo("Removed Ash.", GALLERY_ORDERS, "Undo remove Ash", ());
            helped.help = vec!["Its notes stay in the campaign folder.".to_owned()];
            helped
        },
        "undo-ash",
        cx,
    );
    let rook_pane = undo_pane(
        "rook",
        px(420.0),
        PlainLine::for_test_undo("Removed Rook.", GALLERY_ORDERS + 1, "Undo remove Rook", ()),
        "undo-rook",
        cx,
    );
    let mut page = div()
        .flex()
        .flex_col()
        .gap(L)
        .child(kit::page_header(
            "Kit gallery",
            Some("every part".into()),
            vec![
                kit::Button::secondary("g-open-dialog", "Open dialog")
                    .on_click(cx.listener(|root, _, _, cx| {
                        if let Some(gallery) = &mut root.gallery {
                            gallery.dialog = true;
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            ],
        ))
        .child(buttons)
        .child(fields)
        .child(choices)
        .child(
            div()
                .flex()
                .flex_row()
                .gap(theme::XL)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(theme::S)
                        .child(messages)
                        .child(ash_pane),
                )
                .child(lists)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(L)
                        .child(markdown)
                        .child(rook_pane),
                ),
        )
        .child(kit::empty_state(
            icons::CAMPAIGN,
            "Nothing planned yet",
            "Plan a fight to see it here.",
            None::<AnyElement>,
        ));
    if gallery.dialog {
        let close = cx.listener(|root, _, _, cx| {
            if let Some(gallery) = &mut root.gallery {
                gallery.dialog = false;
            }
            cx.notify();
        });
        page = page.child(
            kit::Dialog::new("g-dialog", "Unsaved changes")
                .child(kit::text(
                    Type::Body,
                    c.text,
                    "“Ash Exposure” in the Ashen Marches package has unsaved changes.",
                ))
                .child(kit::text(
                    Type::Small,
                    c.muted,
                    "Save and close, keep editing, or close and lose these changes.",
                ))
                .destructive(kit::Button::destructive("g-discard", "Discard and close"))
                .action(kit::Button::secondary("g-keep-editing", "Keep editing").on_click(close))
                .action(kit::Button::primary("g-save", "Save and close"))
                .on_escape({
                    let root = cx.entity().downgrade();
                    move |_, cx| {
                        let _ = root.update(cx, |root, cx| {
                            if let Some(gallery) = &mut root.gallery {
                                gallery.dialog = false;
                            }
                            cx.notify();
                        });
                    }
                }),
        );
    }
    kit::scroll_column("g-scroll", page).into_any_element()
}
