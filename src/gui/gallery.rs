use super::{icons, kit, theme};
use crate::gui::kit::{v_flex, wrapping_row};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, px,
};
use theme::{L, S, Type};

mod layouts;
mod native;

#[cfg(test)]
mod tests;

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
}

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
}

#[derive(Default)]
pub(crate) struct Gallery {
    page: usize,
    layouts: layouts::Samples,
    receipt: Option<gpui::SharedString>,
    pub name: String,
    pub notes: String,
    pub remember: bool,
    pub sync: bool,
    pub tab: usize,
    pub kind: Option<&'static str>,
    pub dialog: bool,
    dialog_origin: kit::pane_step::Detour<()>,
    #[cfg(test)]
    pub pressed: Vec<&'static str>,

    pub fights: Option<usize>,
    pub gone: Option<u32>,
    pub revision: u64,
    pub fight: Option<u32>,
    pub picked: Option<kit::Pick<u32>>,

    pub rematch: Option<u32>,
}

#[cfg(test)]
thread_local! {


    pub(crate) static FIGHT_ROWS_ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static FIGHT_FINDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

struct Fights;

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

impl<V: Host> kit::PickerSource<V> for Fights {
    type Key = u32;
    type Matches = Vec<u32>;
    type Revision = u64;

    fn revision(&self, root: &V) -> u64 {
        root.gallery().revision
    }

    fn find(&self, root: &V, words: &str) -> Vec<u32> {
        #[cfg(test)]
        FIGHT_FINDS.with(|finds| finds.set(finds.get() + 1));
        let gallery = root.gallery();
        (0..gallery.fights.unwrap_or(40) as u32)
            .filter(|key| Some(*key) != gallery.gone)
            .filter(|key| words.is_empty() || fight(*key).0.to_lowercase().contains(words))
            .collect()
    }

    fn count(&self, matches: &Self::Matches) -> usize {
        matches.len()
    }

    fn ranked(&self, _: &Self::Matches) -> bool {
        true
    }

    fn preselect(&self, _: &V, matches: &Self::Matches, words: &str, _: bool) -> Option<usize> {
        if let [first, second, ..] = matches.as_slice()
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
        matches: &Self::Matches,
        range: std::ops::Range<usize>,
    ) -> Vec<kit::PickerRow<u32>> {
        let keys = matches.get(range).unwrap_or_default();
        #[cfg(test)]
        FIGHT_ROWS_ASKED.with(|asked| asked.set(asked.get() + keys.len()));
        keys.iter()
            .copied()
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

    fn position(&self, _: &V, matches: &Self::Matches, key: &u32) -> Option<usize> {
        matches.iter().position(|at| at == key)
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
    fn record(&mut self, word: &'static str) {
        self.receipt = Some(word.into());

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

fn undo_pane<V: Host>(
    name: &'static str,
    width: gpui::Pixels,
    word: &'static str,
    cx: &mut Context<V>,
) -> AnyElement {
    let id = name.to_lowercase();
    let scope = kit::UndoScope::new(gpui::SharedString::from(format!("g-pane-{id}")));
    let mut message = kit::Message::new(kit::Tone::Success, format!("Removed “{name}”."));
    if name == "Ash" {
        message = message.detail(kit::help("Its notes stay in the campaign folder."));
    }
    let undo = kit::Undo::new(
        &scope,
        None,
        kit::Button::quiet(gpui::SharedString::from(format!("g-undo-{id}")), "Undo")
            .name(word)
            .hint(word)
            .density(theme::Density::Read),
        kit::on_act(cx, move |root| root.gallery_mut().record(word)),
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
        .footer(message.action(undo));
    div()
        .w(width)
        .max_w_full()
        .h(px(150.0))
        .child(pane)
        .into_any_element()
}

pub(super) fn render<V: Host>(root: &mut V, window: &mut Window, cx: &mut Context<V>) -> gpui::Div {
    let page = root.page_focus().clone();
    let gallery = root.gallery_mut();
    gallery
        .dialog_origin
        .show((), gallery.dialog, &page, window, cx);
    let page = root.gallery().page;
    let tabs = kit::Segmented::new("g-pages", ["Controls", "List and editor"], page).on_select(
        kit::on_edit(cx, |root, at: &usize| root.gallery_mut().page = *at),
    );
    let mut actions = vec![tabs.into()];
    if page == 0 {
        actions.push(
            kit::Button::secondary("g-open-dialog", "Open dialog")
                .on_click(kit::clicked(cx, |root| root.gallery_mut().dialog = true))
                .into(),
        );
    }
    let body = if page == 0 {
        controls(root.gallery(), window, cx)
    } else {
        layouts::editor(root, cx)
    };
    kit::tabs::scope(v_flex().size_full(), "g-pages")
        .on_action(cx.listener(|root, _: &super::Save, _, cx| {
            root.gallery_mut().receipt = Some("Save".into());
            cx.notify();
        }))
        .child(kit::page_header(
            "Kit gallery",
            Some("Sample data only".into()),
            actions,
        ))
        .child(div().flex_1().min_h_0().child(body))
}

#[cfg(test)]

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
        .child(
            kit::MenuButton::new(
                "g-layer-menu",
                kit::Button::quiet("g-layer-open", "Row actions"),
            )
            .item(kit::MenuItem::new("Roll the bite").on_click(cx.listener(press("Roll the bite"))))
            .item(
                kit::MenuItem::new("Skip the bite").on_click(cx.listener(press("Skip the bite"))),
            ),
        );
    let saved = kit::UndoScope::new("g-saved");
    let undo_save = kit::on_act(cx, |root| {
        root.gallery_mut().record("Undo save Bridge Ambush");
    });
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
                    kit::IconButton::new("g-dismiss", icons::CLOSE, "Dismiss this message")
                        .on_click(kit::clicked(cx, show("Dismiss this message"))),
                ),
        )
        .child(
            row()
                .child(kit::secondary_text("HP"))
                .child(kit::hp::readout(Some(30), Some(30), Type::Small))
                .child(kit::hp::readout(Some(12), Some(30), Type::Small)),
        )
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
        );
    let controls = v_flex()
        .gap(S)
        .child(
            kit::Stepper::new("g-number", "Players", gallery.layouts.players, 1..=12).on_change(
                kit::on_edit(cx, |root, n: &i64| root.gallery_mut().layouts.players = *n),
            ),
        )
        .child(
            kit::QuietSection::new("g-more-controls", "About this example")
                .child(kit::help("Changes stay in memory.")),
        )
        .child(kit::markdown(
            "g-example",
            "## Ash Exposure\\n\\n- On a failure, take one level of exhaustion.",
        ))
        .child(undo_pane("Rook", px(420.), "Undo remove Rook", cx));
    let mut page = v_flex().gap(L).child(fields).child(choices).child(
        kit::flex_row()
            .gap(L)
            .child(
                v_flex()
                    .gap(S)
                    .flex_1()
                    .min_w_0()
                    .child(messages)
                    .child(undo_pane("Ash", px(320.), "Undo remove Ash", cx)),
            )
            .child(controls.flex_1().min_w_0()),
    );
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
                .child(kit::scroll_column("g-scroll", page)),
        )
        .child(kit::secondary_text(feedback).pt(theme::S))
        .into_any_element()
}
