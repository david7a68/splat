use super::{icons, kit, theme};
use crate::gui::kit::{v_flex, wrapping_row};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, px,
};
use splat_content::content::creature_filter::{Facet, Filter};
use theme::{L, S};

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
    fn room(&self, window: &Window, cx: &gpui::App) -> gpui::Pixels;
}

#[cfg(test)]
impl Host for super::SplatRoot {
    fn page_focus(&self) -> &gpui::FocusHandle {
        &self.focus
    }

    fn room(&self, window: &Window, cx: &gpui::App) -> gpui::Pixels {
        self.page_width(window, cx)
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
    return_to_controls: bool,
    layouts: layouts::Samples,
    receipt: Option<gpui::SharedString>,
    pub name: String,
    sample_code: Option<String>,
    directions: String,
    directions_scroll: gpui::ScrollHandle,
    level: String,
    pub remember: bool,
    pub sync: bool,
    toll_paid: bool,
    visible_task: std::rc::Rc<std::cell::Cell<Option<usize>>>,
    filter: Filter,
    find: kit::FindHandle,
    ferry_added: bool,
    pub tab: usize,
    pub kind: Option<&'static str>,
    pub dialog: bool,
    #[cfg(test)]
    pub pressed: Vec<&'static str>,

    pub fights: Option<usize>,
    pub fight: Option<Fight>,
    pub gone: Option<u32>,
    pub picked: Option<kit::Pick<Fight>>,

    pub rematch: Option<Fight>,
    open_rematch: bool,
}

#[cfg(test)]
thread_local! {
    pub(crate) static FIGHT_ROWS_ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static FIGHT_FINDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

struct Fights;

/// The number belongs to the fight, not to its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fight(pub u32);

impl<V: Host> kit::Identity<V> for Fight {}

fn fight(key: u32) -> (String, Option<kit::picker::Detail>) {
    use kit::picker::Detail;

    match key {
        0 => (
            "Bridge Ambush".to_owned(),
            Some(Detail::Path("Encounters/North/Bridge Ambush.md".into())),
        ),
        1 => (
            "Bridge Ambush".to_owned(),
            Some(Detail::Path("Encounters/South/Bridge Ambush.md".into())),
        ),
        // In Rematch, search for “river crossing”. Hover or arrow to a name.
        // Both round counts and the bottom frame stay clear of the hint.
        4 | 5 => {
            let side = if key == 4 { "east" } else { "west" };
            (
                format!(
                    "Fight {key} at the old river crossing beyond the harbour wall by the {side} tower"
                ),
                None,
            )
        }
        // In Add fight, type “Fight” and use Down to reach these two in a full list.
        // The menu reserves a line for the hint. A picker at a note's caret
        // uses the space outside its measured frame instead.
        14 | 15 => {
            let side = if key == 14 { "north" } else { "south" };
            (
                format!(
                    "Fight {key} on the last night of the harvest fair when the watch captain \
                     and the smugglers meet under the old lighthouse by the {side} gate"
                ),
                None,
            )
        }
        // In Add fight, search for “Toll House”. Hover a cut roster to see its bank too.
        32 | 33 => {
            let bank = if key == 32 { "North" } else { "South" };
            (
                "Toll House".to_owned(),
                Some(Detail::PathThen(
                    format!("Encounters/The Emberfall Marches/Roads and rivers/{bank} bank/Toll House.md").into(),
                    "XP 600 · Low · 2 × Cinder Wolf, 1 × Ember Cultist, 1 × Toll Keeper".into(),
                )),
            )
        }
        // Search for “night watch”. Hover or Tab to compare the keys with the full source beside them.
        34 | 35 => {
            let side = if key == 34 { "north" } else { "south" };
            let lead = "river-crossing-";
            let key = format!("{lead}{side}-by-the-ruined-bridge");
            (
                "Night watch at the crossing".to_owned(),
                Some(Detail::FileKey {
                    file: "Roads and rivers/The ruined bridge at the border.md".into(),
                    key: key.into(),
                    differences: vec![lead.len()],
                }),
            )
        }
        _ => (format!("Fight {key}"), None),
    }
}

impl<V: Host> kit::PickerSource<V> for Fights {
    type Key = Fight;
    type Matches = Vec<u32>;
    type Revision = (Option<usize>, Option<u32>);

    fn revision(&self, root: &V) -> Self::Revision {
        (root.gallery().fights, root.gallery().gone)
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

    fn preselect(&self, _: &V, matches: &Self::Matches, words: &str) -> Option<usize> {
        if let [first, second, ..] = matches.as_slice()
            && fight(*first).0.eq_ignore_ascii_case(words)
            && fight(*second).0.eq_ignore_ascii_case(words)
        {
            return None;
        }
        Some(0)
    }

    fn create_detail(&self, _: &V, words: &str) -> Option<kit::picker::Detail> {
        // Type an unknown name to see the file destination and the default line above Create.
        // A list that excludes matches can name the kind it needs with PickerSource::no_match_for_create.
        Some(kit::picker::Detail::Path(
            format!("Encounters/{words}.md").into(),
        ))
    }

    fn rows(
        &self,
        _: &V,
        matches: &Self::Matches,
        range: std::ops::Range<usize>,
    ) -> Vec<kit::PickerRow<Fight>> {
        let keys = matches.get(range).unwrap_or_default();
        #[cfg(test)]
        FIGHT_ROWS_ASKED.with(|asked| asked.set(asked.get() + keys.len()));
        keys.iter()
            .copied()
            .map(|key| {
                // For a folder or number that is part of the title, use Detail::Suffix.
                let (words, detail) = fight(key);
                kit::PickerRow {
                    key: Fight(key),
                    words: words.into(),
                    detail,
                }
            })
            .collect()
    }

    fn sides(&self, _: &V, matches: &Self::Matches, row: usize) -> kit::picker::Sides {
        let night = |row: usize| matches.get(row).map(|key| key / 5 + 1);
        let own = night(row).unwrap_or_default();
        let starts = row.checked_sub(1).and_then(night) != Some(own);
        let label = starts.then(|| format!("Night {own}"));
        kit::picker::Sides {
            group: Some(label.unwrap_or_default().into()),
            facts: vec![crate::design::count(own as usize, "round", "rounds").into()],
        }
    }

    fn position(&self, _: &V, matches: &Self::Matches, key: &Fight) -> Option<usize> {
        matches.iter().position(|at| *at == key.0)
    }
}

fn press<V: Host>(
    cx: &Context<V>,
    word: &'static str,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    kit::clicked(cx, move |root| root.gallery_mut().record(word))
}

impl Gallery {
    fn record(&mut self, word: &'static str) {
        self.receipt = Some(word.into());

        #[cfg(test)]
        self.pressed.push(word);
    }
}

fn undo_pane<V: Host>(
    name: &'static str,
    width: gpui::Pixels,
    word: &'static str,
    cx: &mut Context<V>,
) -> AnyElement {
    let id = name.to_lowercase();
    let result = format!("Removed “{name}”.");
    let message = if name == "Ash" {
        kit::Message::new(kit::Tone::Success, result)
            .detail(kit::help("Its notes stay in the campaign folder."))
    } else {
        let why = "Save or discard the open note first.";
        kit::Message::new(
            kit::Tone::Warning,
            crate::design::acts::refused_undo(why, &result),
        )
    };
    let undo = kit::undo_button(
        kit::Button::quiet(gpui::SharedString::from(format!("g-undo-{id}")), "Undo")
            .name(word)
            .hint(word)
            .density(theme::Density::Read),
        kit::on_act(cx, move |root| root.gallery_mut().record(word)),
    );
    let pane = kit::Pane::new(gpui::ElementId::Name(format!("g-pane-{id}").into()))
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
        .h(px(200.0))
        .child(pane)
        .into_any_element()
}

pub(super) fn render<V: Host>(root: &mut V, window: &mut Window, cx: &mut Context<V>) -> gpui::Div {
    let page = root.page_focus().clone();
    kit::pane_step::settle(&page, window, cx);
    let page = root.gallery().page;
    // For a long list shown in a picker, keep this scope and register tabs::menu_row
    // with the count, chosen index and same handler. Canvas does this at narrow widths.
    let tabs = kit::Segmented::new("g-pages", ["Controls", "List and editor"], page).on_select(
        kit::on_edit(cx, |root, at: &usize| root.gallery_mut().page = *at),
    );
    let dialog = kit::Button::secondary("g-open-dialog", "Open dialog");
    let dialog = dialog.on_click(kit::clicked(cx, |root| root.gallery_mut().dialog = true));
    let status = kit::Status::new(
        icons::WARN,
        "2 files need fixing",
        theme::colors().result.warning,
    );
    let draft = kit::Status::new(icons::DRAFT, "Draft", theme::colors().muted);
    let state = kit::MenuButton::status("g-state", kit::status_link("g-state", draft))
        .item(kit::MenuItem::new("Ready").on_click(press(cx, "Ready")));
    let sort = kit::MenuButton::new("g-sort", kit::Button::quiet("g-sort-button", "Sort"))
        .item(kit::MenuItem::new("By name").on_click(press(cx, "By name")));
    let mut header = kit::Header::new("Kit gallery").tabs(tabs);
    // The dialog and the name of the last act belong to this view.
    if page == 0 {
        header = header
            .count(Some("Sample data only"))
            .status(Some(
                kit::status_link("g-files", status).on_click(press(cx, "Files to fix")),
            ))
            .status(Some(state))
            .quiet(sort)
            .quiet(kit::Button::quiet("g-quiet", "Quiet act").on_click(press(cx, "Quiet act")))
            .main(dialog)
            .more(kit::MenuItem::new("Rare act").on_click(press(cx, "Rare act")));
    } else {
        let kind = root.gallery().kind.or(Some(KINDS[0]));
        let scope = kit::Dropdown::keyed(
            "g-scope",
            "What the page shows",
            KINDS.map(|kind| (kind, kind)),
            kind,
        );
        let scope = scope
            .small()
            .on_select(kit::on_edit(cx, |root, kind: &&str| {
                root.gallery_mut().kind = Some(*kind)
            }));
        let words = "Connected · Last read 2 min ago";
        let news = kit::Status::new(icons::REFRESH, words, theme::colors().muted);
        let show = press(cx, "Show draft");
        let held = kit::pane_step::held_form(
            "g-held",
            "character",
            "Mira of the North Road and the Old Ferry",
            show,
        );
        let header_scope = header.scope(Some(scope), px(110.0), window);
        header = header_scope.held(Some(held)).news(news);
    }
    let header = header.draw(root.room(window, cx), window, cx);
    let body = if page == 0 {
        controls(root.gallery_mut(), window, cx)
    } else {
        root.gallery_mut().return_to_controls = true;
        layouts::editor(root, cx)
    };
    kit::tabs::scope(v_flex().size_full(), "g-pages")
        .on_action(|_: &super::keys::NewItem, window, cx| kit::new_key::press(window, cx))
        .on_action(cx.listener(|root, _: &super::Save, _, cx| {
            root.gallery_mut().receipt = Some("Save".into());
            cx.notify();
        }))
        .child(header)
        .child(div().flex_1().min_h_0().child(body))
}

const KINDS: [&str; 17] = [
    "Creature",
    "Spell",
    "Item",
    "Condition",
    "Action",
    "Feat",
    "Background",
    "Class",
    "Species",
    "NPC",
    "Location",
    "Organization",
    "Storyline",
    "Encounter",
    "Group",
    "Session",
    "Event",
];

fn controls<V: Host>(
    gallery: &mut Gallery,
    window: &mut Window,
    cx: &mut Context<V>,
) -> AnyElement {
    let row = || wrapping_row().gap(theme::S);

    let start = kit::focus::own_stop(&"g-primary".into(), window, cx);
    if std::mem::take(&mut gallery.return_to_controls) {
        kit::focus::restore_if_visible(&start, window, cx);
    }
    let effect = kit::focus::own_stop(&"g-effect".into(), window, cx);
    let buttons = kit::button::inline_line([
        kit::Button::primary("g-primary", "Start fight")
            .track(&start)
            .on_click(press(cx, "Start fight")),
        kit::Button::secondary("g-key", "Save")
            .key("Ctrl+S")
            .always_show_focus()
            .on_click(press(cx, "Save")),
        kit::Button::primary("g-blocked", "Connect")
            .blocked(Some("Paste your sign-in cookie first."))
            .on_click(press(cx, "Connect")),
        kit::Button::secondary("g-effect", "Enter room")
            .track(&effect)
            .key_slot("10", effect.is_focused(window))
            .suffix(Some("+10"))
            .hint("Elapsed race time +10")
            .hint_beside_pane()
            .on_click(press(cx, "Enter room")),
    ]);
    let field = |label: &'static str, width, control: AnyElement| {
        div()
            .w(px(width))
            .child(kit::field(label, None, None, control))
    };
    // Name takes its own typing. A page that sends it a first letter from another control
    // would use focus_typed() for that frame so the field can undo the letter too.
    let mut name = kit::TextField::new("g-name", gallery.name.clone())
        .name("Name")
        .text_type(theme::Type::Title)
        .placeholder(gallery.kind.unwrap_or("Choose a kind"))
        .on_enter(kit::on_act(cx, |root| {
            root.gallery_mut().record("Submitted name")
        }))
        .on_change(kit::on_edit(cx, |root, words: &str| {
            words.clone_into(&mut root.gallery_mut().name)
        }));
    let input = name.search_edit(window, cx);
    let layer = kit::layer::suggestions(input.focused(window, cx), px(280.), window, cx);
    let name = if let Some(layer) = layer.filter(|_| input.words == "Mi") {
        let take = move |window: &mut Window, cx: &mut gpui::App| input.replace("Mira", window, cx);
        let field = div().child(name.on_enter(take.clone()));
        let row = kit::Row::new("g-name-mira", "Mira")
            .detail("The miller at North Gate", true)
            .selected(true)
            .on_click(move |_, window, cx| take(window, cx))
            .child(kit::body_text("Mira"));
        layer
            .attach(field, &"g-name-choices".into(), move |layer| {
                layer.child(row)
            })
            .into_any_element()
    } else {
        kit::Picker::new("g-name-picker", "Name", Fights, cx)
            .in_field(name, input.words.clone())
            .on_pick(move |_, pick, window, cx| {
                if let kit::Pick::Row(key) = pick {
                    input.replace(fight(key.0).0, window, cx);
                }
                kit::Answer::Took
            })
            .into_any_element()
    };
    let kind = kit::Dropdown::keyed(
        "g-kind",
        "Kind",
        KINDS.map(|kind| (kind, kind)),
        gallery.kind,
    )
    .placeholder("Choose a kind")
    .on_select(kit::on_edit(cx, |root, kind: &&str| {
        root.gallery_mut().kind = Some(*kind)
    }));
    // Type a fight name. This search is inside the picker, so Escape clears it before closing.
    let fights = kit::Picker::new("g-picker", "Fight", Fights, cx)
        .chosen(
            gallery
                .fight
                .map_or_else(|| "No fight".to_owned(), |key| fight(key.0).0),
            gallery.fight,
        )
        .search_name("Find a fight")
        .search_heading("Fight for Session 3")
        .choices_width(theme::FORM_WIDTH)
        .clear("No fight")
        .create("Create")
        .create_alternate("Create a rematch", |root, words, _, _| {
            root.gallery_mut().open_rematch = true;
            root.gallery_mut().picked =
                Some(kit::Pick::Create(format!("Rematch of {}", words.trim())));
        })
        .on_pick(|root, pick, _, _| {
            if pick == kit::Pick::Row(Fight(7)) {
                return kit::Answer::Refused("Fight 7 is in use. Pick another.".into());
            }
            let gallery = root.gallery_mut();
            gallery.fight = match &pick {
                kit::Pick::Row(key) => Some(*key),
                _ => None,
            };
            gallery.picked = Some(pick);
            kit::Answer::Took
        });
    let change = kit::IconButton::link_caret("g-value-change", "Change next fight");
    let next = kit::Link::object("g-value-link", "Bridge Ambush", None).wrap();
    // In Change next fight, type “Toll House”. Tab into the list or hover a cut
    // detail for the whole name, folder and roster. Down changes the bank.
    let next = kit::Picker::new("g-value-picker", "Next fight", Fights, cx)
        .on_value(next.on_click(press(cx, "Bridge Ambush")), change)
        .removal(Some("Clear value"))
        .on_pick(|root, pick, _, _| {
            root.gallery_mut().picked = Some(pick);
            kit::Answer::Took
        });
    let value = kit::Button::value("g-value", "watch captain").name("Change occupation");
    let code = kit::TextField::new(
        "g-code",
        gallery
            .sample_code
            .clone()
            .unwrap_or_else(|| "sample-code".into()),
    )
    .name("Sample code")
    .masked("sample code")
    .on_change(kit::on_edit(cx, |root, words: &str| {
        root.gallery_mut().sample_code = Some(words.to_owned())
    }));
    let source = cx.entity();
    let add = kit::picker::menu(
        "g-add-fight",
        kit::Button::quiet("g-add-fight-button", "Add fight"),
        "Find a fight to copy",
        kit::help("Choose a fight or type the name of one to copy."),
        move |cx| {
            kit::picker::Hosted::new(
                "g-add-fight-list",
                "Copies",
                (Fights, source),
                Some("Create".into()),
                |root, pick, _, window, cx| {
                    root.gallery_mut().picked = Some(pick);
                    kit::menu::close_open_popup(window, cx);
                    kit::Answer::Took
                },
                cx,
            )
            .create_as(|_, words| {
                use kit::picker::Proposal;
                // Type “Bridge” to see the reason beside the two Bridge Ambush choices.
                if words.eq_ignore_ascii_case("Bridge") {
                    Proposal::Blocked("A group is named Bridge copy. Type another name.".into())
                } else {
                    Proposal::Create(format!("{words} copy"))
                }
            })
            .stacked()
        },
    );
    let values = row()
        .child(value.on_click(press(cx, "Change occupation")))
        .child(next)
        .child(
            kit::h_flex()
                .gap(S)
                .child(kit::secondary_text("Sample code"))
                .child(
                    div()
                        .relative()
                        .w(px(240.))
                        .child(code)
                        .child(kit::layer::keep_clear("g-picker")),
                ),
        )
        .child(add);
    let rematch = {
        let picker = kit::Picker::new("g-picker-rematch", "Rematch", Fights, cx);
        match gallery.rematch {
            Some(key) => picker.chosen(fight(key.0).0, Some(key)),
            None => picker.placeholder("Choose a rematch"),
        }
    }
    .stacked_rows(px(400.))
    .search_name("Find a rematch")
    .open_search(std::mem::take(&mut gallery.open_rematch))
    .initial_search(match &gallery.picked {
        Some(kit::Pick::Create(words)) => words.clone(),
        _ => String::new(),
    })
    .clear("No rematch")
    .on_pick(|root, pick, _, _| {
        root.gallery_mut().rematch = match pick {
            kit::Pick::Row(key) => Some(key),
            _ => None,
        };
        kit::Answer::Took
    });
    let rematch = match gallery.rematch {
        Some(_) => kit::fact::dotted_after(
            div().flex_1().min_w_0().child(rematch),
            kit::secondary_text("Session 3"),
        )
        .into_any_element(),
        None => rematch.into_any_element(),
    };
    let fields = row()
        .items_start()
        .child(field("Name", 280., name))
        .child(field("Kind", 220., kind.into_any_element()))
        .child(field("Fight", 240., fights.into_any_element()))
        .child(field("Rematch", 240., rematch));
    let fields = v_flex().gap(L).child(fields).child(values);
    let toggle = |field: fn(&mut Gallery) -> &mut bool| {
        kit::clicked(cx, move |root| {
            let value = field(root.gallery_mut());
            *value = !*value;
        })
    };
    let values = || {
        std::sync::Arc::new(kit::creature_filter::Choices::from([
            (
                Facet::Challenge,
                [("1/4".into(), 3), ("1".into(), 2)].into(),
            ),
            (
                Facet::Type,
                [("Fey".into(), 3), ("Dragon".into(), 2)].into(),
            ),
            (Facet::Size, [("Small".into(), 5)].into()),
        ]))
    };
    let filter = kit::FilterBar::with_shortcuts(
        "g-filter",
        &gallery.filter,
        values,
        &[Facet::Challenge, Facet::Type],
        window,
        cx,
    )
    .fits(Some(0.5))
    .counts_help("Catalogue counts ignore search and filters.")
    .on_change(kit::on_edit(cx, |root: &mut V, filter: &Filter| {
        root.gallery_mut().filter = filter.clone()
    }));
    let choices = row()
        .gap_y(theme::XS)
        .child(
            // A popup blocks pane steps. For actions that stay beside a selection,
            // use menu::floating_bar instead, as on a canvas.
            kit::MenuButton::new(
                "g-menu",
                kit::Button::quiet("g-menu-button", "Packages")
                    .fit()
                    .icon_after(icons::DOWN),
            )
            .item(
                kit::MenuItem::new("Rename")
                    .icon(icons::EDIT)
                    .key("F2")
                    .on_click(press(cx, "Rename")),
            )
            .item(kit::key_list::move_at_edge(true, true))
            .item(
                kit::MenuItem::new("Remove")
                    .removal()
                    .on_click(press(cx, "Remove")),
            ),
        )
        .child(
            kit::tabs::scope(div(), "g-tabs").child(
                kit::Segmented::new(
                    "g-tabs",
                    ["Packages", "Rules and runs", "Link and folder"],
                    gallery.tab,
                )
                .toggle(
                    kit::IconButton::new("g-tabs-details", icons::DETAILS, "Show details")
                        .hint_above()
                        .on_click(press(cx, "Show details")),
                )
                .on_select(kit::on_edit(cx, |root, index: &usize| {
                    root.gallery_mut().tab = *index;
                }))
                .on_rename(kit::on_edit(cx, |root, index: &usize| {
                    root.gallery_mut().tab = *index;
                    root.gallery_mut().record("Rename tab");
                })),
            ),
        )
        .child(filter)
        .child(kit::reading("Reading content…"))
        .child(
            // A narrow choice wraps the label inside the same press target.
            div().w(px(128.)).child(
                kit::Checkbox::new("g-remember", "Remember my sign-in", gallery.remember)
                    .on_click(toggle(|g| &mut g.remember)),
            ),
        )
        .child(
            kit::Switch::new("g-sync", "Combat sync", gallery.sync)
                .on_click(toggle(|g| &mut g.sync)),
        )
        .child(
            kit::MenuButton::more_labeled("g-layer-menu", "g-layer-open", "Bite", "Row actions")
                .item(kit::MenuItem::new("Roll the bite").on_click(press(cx, "Roll the bite")))
                .item(
                    kit::MenuItem::keyed("skip", "Skip the bite")
                        .on_click(press(cx, "Skip the bite")),
                ),
        )
        .child(
            kit::Button::quiet("g-review-skip", "Review skip").on_click(|_, window, cx| {
                kit::menu::open_item("g-layer-menu", "skip", window, cx);
            }),
        );
    // The die stands before the words of its roll. A page turns it with d20::turn().
    let die = |face, word: &'static str| {
        let word = kit::text(theme::Type::Title, kit::d20::color(face), word);
        row().child(kit::d20::die(face, 0.0)).child(word)
    };
    let choices = choices
        .child(die(20, "Crit"))
        .child(die(1, "Miss"))
        .child(kit::RollNumber::new(
            "g-roll-number",
            "+3",
            theme::Type::Numeral,
            splat_content::content::dice_text::RollLink::d20(
                splat_content::content::dice_text::D20::Skill,
                3,
                "Stealth",
            ),
            "Wolf".into(),
        ))
        .child(kit::help(
            "Shift+F10 opens Roll. A combat roll moves the keyboard from text outside the fight to the card. A save in an action uses that action’s counter.",
        ));
    let saved = kit::PaneStop::new("g-saved");
    let undo_save = kit::on_act(cx, |root| {
        root.gallery_mut().record("Undo save Bridge Ambush");
    });
    let names = splat_content_ui::npc_generator::Tables::read([(
        "Names.md",
        "<!-- splat:rolls key=npc-name dice=1d6 -->\n\n| d6 | Name |\n|---|---|\n| 1 | Tally |\n",
    )]);
    let messages = saved
        .column()
        .gap(theme::S)
        .child(kit::help("Results use a free header or the foot of a column. Undo keeps that column. Leave space above low tiles for older results. Keep new rows and fixed tools clear. Only scrolling rows pass under the result. Pickers open over results. After eight seconds, use Recent actions. Undo names a hidden draft before acting. The pane scrolls to a refusal."))
        .child(
            kit::Message::new(kit::Tone::Success, "Saved “Bridge Ambush”.").action(
                kit::undo_button(
                    kit::Button::quiet("g-undo", "Undo")
                        .name("Undo save Bridge Ambush")
                        .hint("Undo save Bridge Ambush")
                        .warning_below(),
                    undo_save,
                ),
            ),
        )
        .child(
            div().w(px(320.)).child(
                kit::Message::new(kit::Tone::Info, "The two guards tied at 12.").action(
                    kit::Button::pair("g-tie", std::rc::Rc::new(crate::design::acts::NamePair {
                        verb: "Move",
                        first: "the guard at the ferry".into(),
                        between: "before",
                        second: "the guard at the gate".into(),
                    }))
                        .on_click(press(cx, "Move the guard at the ferry")),
                ),
            ),
        )
        .child(kit::button::file_choice(
            kit::Button::secondary("g-separate", "Separate")
                .name("Make South/Gate.md a separate note")
                .on_click(press(cx, "Separate South/Gate.md")),
            "South/Gate.md".into(),
            Some("North/Gate.md keeps the ID.".into()),
        ))
        .child(
            kit::Message::new(
                kit::Tone::Warning,
                "D&D Beyond has not confirmed changes to Mira.",
            )
            .action(
                kit::Button::destructive("g-lose", "Stop and close")
                    .on_click(press(cx, "Stop and close")),
            )
            .action(
                kit::Button::secondary("g-keep", "Keep running")
                    .on_click(press(cx, "Keep running")),
            ),
        )
        .child(
            div().w(px(320.0)).child(
                kit::Message::new(kit::Tone::Warning, "Mira has unsaved changes.")
                    .action(
                        kit::Button::secondary("g-narrow-keep", "Go back")
                            .on_click(press(cx, "Go back")),
                    )
                    .action(
                        kit::Button::destructive("g-narrow-lose", "Close without saving")
                            .on_click(press(cx, "Close without saving")),
                    ),
            ),
        )
        .children(names.problems.iter().map(kit::npc_card::table_warning))
        .child(
            kit::Message::new(kit::Tone::Warning, "The entry moved to Watch/Ash.md.")
                .copy_named_draft("g-copy-ash", "Ash stands watch.", "Copy my draft of Watch/Ash.md")
                .draft_choices(
                    ("g-write-moved", "Save my draft to Ash.md"),
                    ("g-read-moved", "Use disk version"),
                    kit::message::DraftRisk::WriteTo("Watch/Ash.md".into()),
                    kit::on_edit(cx, |root: &mut V, choice: &crate::design::DraftChoice| {
                        root.gallery_mut().record(match choice {
                            crate::design::DraftChoice::Keep => "Replace file",
                            crate::design::DraftChoice::Discard => "Use disk version",
                        });
                    }),
                ),
        )
        .child(
            kit::Message::new(kit::Tone::Warning, "Bridge.json changed on disk.")
                .action(
                    kit::Button::secondary("g-copy-fight", "Save as a new file")
                        .on_click(press(cx, "Save as a new file")),
                )
                .confirm_replace(
                    kit::Button::destructive("g-replace-fight", "Replace the file with this fight"),
                    Some("Bridge.json changed on disk.".into()),
                    press(cx, "Replace file"),
                ),
        )
        .child(
            div().w(px(320.0)).child(
                kit::Message::new(kit::Tone::Warning, "The campaign folder is missing.")
                    .action(
                        kit::Button::secondary("g-choose-folder", "Choose the new folder…")
                            .on_click(press(cx, "Choose the new folder…")),
                    )
                    .confirm_action(
                        kit::Button::quiet("g-create-folder", "Create campaign folder"),
                        kit::MenuItem::new("Create empty folder")
                            .detail("This will not restore your notes.")
                            .on_click(press(cx, "Create empty folder")),
                    ),
            ),
        );
    // Edit Players, clear it, then press Escape. The last valid count comes back.
    let (players, rejected) = gallery.layouts.players.field();
    let set = kit::on_edit(cx, |root: &mut V, n: &i64| {
        root.gallery_mut().layouts.players.review(&Ok(*n));
    });
    let shown = kit::body_text(format!("{players} players"));
    let value = kit::Value::new("g-value-press", "Change the players", shown);
    let value = kit::MenuButton::value("g-value", value, move |window, cx| {
        let first = kit::menu::takes_keyboard(window, cx);
        let number = kit::Stepper::new("g-value-number", "Players at the table", players, 1..=12);
        let number = number
            .focus_selected(first)
            .in_layer()
            .on_enter_or_leave(set);
        div().p(S).child(number).into_any_element()
    });
    let save = crate::design::Save {
        changed: true,
        wrong: Some("Correct the count before saving.".into()),
        ..Default::default()
    };
    let review = kit::Button::quiet("g-row", "Show the row")
        .density(theme::Density::Read)
        .on_click(press(cx, "Show the row"));
    let (bar, reason) = kit::SaveBar::new("g-draft", "Save encounter", &save)
        .on_discard(press(cx, "Discard"))
        .reason_line(Some(review));
    let title = "# The crossing\n";
    let words = format!("{title}## At the pier\n\n- [ ] Check the ferry toll.");
    let section = title.len()..words.len();
    let hint = "Play this session to change tasks.";
    let answer = kit::on_act(cx, move |root| root.gallery_mut().record(hint));
    let still = kit::TileProse::new("g-section-editor".into(), words.clone(), Default::default())
        .still(section.clone(), true);
    let visible = gallery.visible_task.clone();
    visible.set(None);
    let task = kit::TileProse::new("g-task".into(), words, Default::default())
        .on_task_visible(move |at| visible.set(Some(at)))
        .on_task_press(Some(hint), move |_, window, cx| answer(window, cx))
        .section(section, &Default::default(), |_, _, _| {});
    // The action follows the styled words and leaves the next line in place.
    let toll = if gallery.toll_paid { "[x]" } else { "[ ]" };
    let log = std::rc::Rc::new(press(cx, "Add to Log"));
    let tick = kit::on_edit(cx, |root: &mut V, task: &kit::markdown::TaskAct| {
        root.gallery_mut().toll_paid = !task.done;
    });
    let receipt = kit::markdown("g-toll", format!("- {toll} Paid the **ferry toll**."))
        .on_task_press(move |task, window, cx| tick(&task, window, cx))
        .written_with_tasks(Some(std::rc::Rc::new(move |task, window, _| {
            let add = kit::Button::quiet("g-toll-log", "Add to Log");
            Some(task.action(add, window, |button| {
                let log = log.clone();
                button
                    .on_click(move |event, window, cx| log(event, window, cx))
                    .into_any_element()
            }))
        })));
    let warning = gallery
        .level
        .is_empty()
        .then(|| "Enter a spell level.".into());
    let level = kit::TextField::new("g-level", gallery.level.clone())
        .name("Spell level")
        .warning(warning.clone())
        .on_enter(kit::on_act(cx, |root| {
            root.gallery_mut().record("Submitted spell level")
        }))
        .on_change(kit::on_edit(cx, |root, level: &str| {
            level.clone_into(&mut root.gallery_mut().level)
        }));
    let choose = kit::IconButton::new("g-level-choose", icons::DOWN, "Suggestions for spell level");
    let set = kit::clicked(cx, |root: &mut V| root.gallery_mut().level = "1".into());
    // Type a level and shorten the window. The field follows the bottom of the view.
    // Tab to Suggestions and press Enter. Undo waits until Escape returns to the button.
    let levels = kit::MenuButton::new("g-level-list", choose)
        .item(kit::MenuItem::new("1").on_click(set))
        .in_field(level);
    let files = crate::library::FileClue::for_paths(&[
        "Party/Northern coast Eastern watch/Guardhouse/Lina.md",
        "Party/Northern coast Western watch/Guardhouse/Lina.md",
        "Party/Southern coast Eastern watch/Guardhouse/Lina.md",
        "Party/Southern coast Western watch/Guardhouse/Lina.md",
    ]);
    let bounds = kit::tooltip::ChoiceBounds::default();
    let lina = bounds.row(kit::list::with_actions(
        kit::list::two_lines(
            kit::body_text("Lina"),
            kit::text::file_choice(theme::colors().muted, &files[0], "Level 5 · AC 16", &bounds),
        ),
        kit::Button::row_add("g-roster-add")
            .name("Add Lina to the roster")
            .on_click(press(cx, "Add Lina to the roster")),
    ));
    let hp = kit::hp::readout(Some(11), Some(41)).temp(5, true);
    let hp = div().w(hp.width(window)).child(hp);
    let controls = v_flex()
        .gap(S)
        .child(kit::field(
            "Players",
            Some("Click once to replace the count.".into()),
            None,
            kit::Stepper::new("g-number", "Players", players, 1..=12)
                .review(
                    rejected,
                    kit::on_edit(cx, |root: &mut V, next| {
                        root.gallery_mut().layouts.players.review(next);
                    }),
                ),
        ))
        .child(value)
        .child(undo_pane("Rook", px(420.), "Undo remove Rook", cx))
        // Redo::Text with RetryWhile for a card and Redo::copy for a saved
        // name or loot line both show this excerpt and copy the full text.
        // The short Copy text button speaks the same action and excerpt as its row.
        .child(kit::acts::redo_copy(
            crate::design::ResultOrder::default(),
            "Added text card.",
            "Follow the river at dusk.".into(),
            crate::design::acts::RedoPreview::Excerpt,
        ))
        .child(
            kit::Message::new(kit::Tone::Warning, "Restore the session ID in Ford.md.").copy_named(
                "g-copy-session",
                "Copy session ID",
                uuid::Uuid::from_u128(1).to_string(),
            ),
        )
        .child(v_flex().child(bar).child(reason))
        .child(kit::selected_look(
            v_flex()
                .relative()
                .child(kit::list::control_row(lina))
                .child(kit::key_list::measured_refusal(
                    "Finish editing the open group first.".into(),
                )),
        ))
        .child(
            div().h(px(160.)).child(
                kit::DraftComparison::new(
                    "g-players",
                    "---\nsplat_name: Ford\n---\n## Party\n#npc\nPlayers: 4",
                    format!("---\nsplat_name: Ford\n---\n## Party\n#npc\nPlayers: {players}"),
                )
                .note_file()
                .file_first(),
            ),
        )
        .child(kit::field("Spell level", None, warning, levels))
        .child(kit::h_flex().gap(S).child(kit::body_text("HP")).child(hp))
        .child(kit::help(
            "In a short window, recording uses compact page buttons. In Splat, holding Ctrl+J or Ctrl+T changes the panel only once.",
        ))
        .child(
            div().w(theme::RAIL_WIDTH).child(
                kit::NavItem::new("g-rail-page", icons::NOTES, "Sample page")
                    .compact()
                    .selected(true)
                    .on_click(press(cx, "Sample page")),
            ),
        );
    let lead = "Harbour · Ferry landing · Old stone ";
    let check = format!("{lead}bridge (closed) · Toll house · North gate");
    let passage = |label| {
        kit::text::match_line(
            theme::Type::Body,
            theme::colors().text,
            label,
            &check,
            lead.len()..lead.len() + "bridge".len(),
        )
    };
    let session =
        "Session 12 · The old ferry across the river below the ruined walls of North Gate";
    let page = v_flex().gap(L).child(fields).child(choices).child(
        kit::flex_row()
            .gap(L)
            .child(
                v_flex()
                    .gap(S)
                    .flex_1()
                    .min_w_0()
                    .child(messages)
                    .child(undo_pane("Ash", px(320.), "Undo remove Ash", cx))
                    .child(task)
                    .child(receipt)
                    .child(kit::help(
                        "The same section in Arrange while the session is in play",
                    ))
                    .child(still)
                    .child(passage("Day 3 · "))
                    .child(passage("Adventuring Gear · ").w(px(170.)))
                    .child(kit::text::fact_line(
                        theme::Type::Small,
                        theme::colors().muted,
                        &[
                            "Creature",
                            "CR 3",
                            "Fight AC 11 · Saved AC 19",
                            "Max HP 62",
                            "Humanoid",
                            "Medium",
                        ],
                    ))
                    .child(kit::text::suffix_line(
                        theme::Type::Small,
                        theme::colors().muted,
                        session,
                        "· Day 2",
                        format!("{session} · Day 2 · Travel"),
                    )),
            )
            .child(controls.flex_1().min_w_0()),
    );
    let find = gallery.find.clone();
    let note = "See **[[Guide.pdf|Fireball]]**, the ==silver key== and the [brass key](splat-missing:Vault.canvas).";
    let table = "| Level | Bonus |\n|---|---|\n| 1–2 | +2 |\n| 3–4 | +3 |";
    let keys = kit::Button::quiet("g-find-key", "Find “key”").on_click(move |_, window, cx| {
        find.excerpt("key", 1, window, cx);
    });
    // Search for “ferry” before adding the last line.
    let append = kit::Button::quiet("g-find-append", "Add “ferry”")
        .blocked(
            gallery
                .ferry_added
                .then_some("The last line is already here."),
        )
        .on_click(kit::clicked(cx, |root: &mut V| {
            let gallery = root.gallery_mut();
            gallery.ferry_added = true;
            gallery.find.appended();
        }));
    let last = if gallery.ferry_added {
        "\n\nThe ferry arrived."
    } else {
        ""
    };
    let example = v_flex()
        .child(kit::button::line([keys, append]))
        .child(kit::FindBar::new("g-find-bar", &gallery.find))
        .child(
            kit::Markdown::new("g-find-note", format!("{note}\n\n{table}{last}"))
                .passage(Some(0..note.len()))
                .find(&gallery.find),
        );
    let map = "Keep.png".as_ref();
    let thumbnail = div()
        .size(theme::XXL * 2.0)
        .child(kit::markdown::framed_error(map));
    let error = kit::secondary_text(kit::markdown::image_error(map));
    let skipped = kit::Message::new(
        kit::Tone::Warning,
        "Splat skipped 2 images (“Bridge.png”, “Pier.png”) for “Locations/Quay.md”. The previous import was still in progress. Try again.",
    );
    let page = page.child(
        example
            .child(kit::h_flex().gap(S).child(thumbnail).child(error))
            .child(skipped),
    );
    let (rows, fit) = kit::scroll::prose_rows(
        "g-directions-space",
        2,
        |limit| gallery.directions.split('\n').take(limit).count().max(2),
        (&gallery.directions_scroll, gpui::Pixels::ZERO),
        window,
        cx,
    );
    let directions = kit::TextEditor::new("g-directions", gallery.directions.clone())
        .name("Directions")
        .text_type(theme::Type::Prose)
        .rows(rows)
        .on_change(kit::on_edit(cx, |root, words: &str| {
            words.clone_into(&mut root.gallery_mut().directions);
        }));
    let form = v_flex()
        .relative()
        .child(kit::field(
            "Directions",
            Some("Add a line for each turn.".into()),
            None,
            directions,
        ))
        .child(fit);
    let sample = kit::scroll_column("g-directions-form", form).tracked(&gallery.directions_scroll);
    let page = page.child(div().max_w(theme::READER_MEASURE).h(px(240.)).child(sample));
    let mut route = String::from(
        "| Day | Departure | Destination | Travelling time | Distance | Night watch |\n|---|---|---|---|---|---|\n",
    );
    for day in 1..=12 {
        route.push_str(&format!(
            "| {day} | West gate | Old mill | 4 hours | 12 miles | Mira |\n"
        ));
    }
    let route = kit::scroll_column("g-route", kit::markdown("g-route-table", route)).reading();
    let page = page.child(
        div()
            .w(theme::PANEL_MIN_WIDTH)
            .h(theme::L * 12.)
            .child(route),
    );
    let dialog = if gallery.dialog {
        let close = |word: &'static str| {
            kit::clicked(cx, move |root| {
                root.gallery_mut().dialog = false;
                root.gallery_mut().receipt = Some(word.into());
            })
        };
        Some(
            kit::Dialog::new("g-dialog", "Unsaved changes")
                .child(kit::body_text(
                    "“Ash Exposure” in the Ashen Marches package has unsaved changes.",
                ))
                .lead(kit::Button::quiet("g-compare", "Compare").on_click(close("Compare")))
                .action(
                    kit::Button::destructive("g-discard", "Close without saving")
                        .on_click(close("Close without saving")),
                )
                .action(kit::Button::secondary("g-go-back", "Go back").on_click(close("Go back")))
                .action(
                    kit::Button::primary("g-save", "Save and close")
                        .on_click(close("Save and close")),
                )
                .on_escape(kit::on_act(cx, |root| root.gallery_mut().dialog = false))
                .present(window, cx),
        )
    } else {
        None
    };
    let feedback = gallery.receipt.as_ref().map_or_else(
        || "Try an action to see its name here. Point at the scroll bar to widen it.".to_owned(),
        |label| format!("Last action · {label}"),
    );

    v_flex()
        .size_full()
        .relative()
        .child(buttons.flex_none().pb(L))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(kit::scroll_column("g-scroll", page).reading()),
        )
        .child(kit::secondary_text(feedback).pt(theme::S))
        .children(dialog)
        .into_any_element()
}
