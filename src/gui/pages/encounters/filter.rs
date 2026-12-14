//! Participant sources and the creature filter shared by both builders.
use super::editor::FILTER;
use crate::gui::theme::{Density, S, Type, TypeFace, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::state_context::Slot;
use gpui::{Context, Div, ElementId, IntoElement, ParentElement, Styled, Window, div};
use splat_content::content::creature_filter::Filter;
use splat_encounters_ui::encounters::model::{GroupMatches, PartyButton, ResultRow};
use std::sync::Arc;

/// The facts' choices for the open menu (`Encounters::filter_choices`), shared from frame to
/// frame.
pub(super) type Choices = Arc<kit::creature_filter::Choices>;

/// The bar's id.
fn bar_id() -> ElementId {
    ElementId::Name("creature-filter".into())
}

/// The id of the Filter menu.
pub(super) fn menu_id() -> ElementId {
    kit::FilterBar::menu_id(&bar_id())
}

/// The Filter button, its menu, and the chips.
pub(super) fn bar(
    filter: &Filter,
    choices: Option<&Choices>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let choices = choices.cloned().unwrap_or_default();
    kit::FilterBar::new(bar_id(), filter, move || choices, window, cx).on_change(kit::on_edit(
        cx,
        |root, filter: &Filter| {
            root.ctx.set(FILTER, filter.clone());
        },
    ))
}

#[derive(Clone, Default)]
enum Source {
    #[default]
    Creatures,
    Groups,
    Party,
}

const SOURCE: Slot<Source> = Slot::new("encounter_participant_source");

pub(super) fn reset(root: &mut SplatRoot) {
    select_source(root, Source::Creatures);
}

fn select_source(root: &mut SplatRoot, source: Source) {
    root.ctx.set(SOURCE, source);
    root.pages.encounters.group_preview = None;
    root.pages.encounters.results.reset();
}

/// The other searches have independent words. Creature search, its ranking and its filters
/// remain as the DM left them when returning from Groups or Party.
pub(super) fn sources(
    root: &mut SplatRoot,
    party: &PartyButton,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> (kit::Segmented, Option<Div>) {
    let source = root.ctx.get(SOURCE).unwrap_or_default();
    let at = match source {
        Source::Creatures => 0,
        Source::Groups => 1,
        Source::Party => 2,
    };
    let tabs = kit::Segmented::keyed(
        "participant",
        [
            ("creatures", "Creatures"),
            ("groups", "Groups"),
            ("party", "Party"),
        ],
        at,
    )
    .on_select(kit::on_edit(cx, |root: &mut SplatRoot, at: &usize| {
        select_source(
            root,
            match at {
                1 => Source::Groups,
                2 => Source::Party,
                _ => Source::Creatures,
            },
        );
        root.app.encounters.ask_focus_search();
    }));
    let (name, words, choices) = match source {
        Source::Creatures => return (tabs, None),
        Source::Groups => {
            let words = root.pages.encounters.group_words.clone();
            let matches = root
                .app
                .encounters
                .find_groups(&words)
                .expect("loaded campaign");
            ("Find a group", words, ChoicesFor::Groups(matches))
        }
        Source::Party => {
            let words = root.pages.encounters.party_words.clone();
            let rows = root.app.encounters.party_choices(&words);
            (
                "Find a party member",
                words,
                ChoicesFor::Party(Arc::new(rows)),
            )
        }
    };
    let count = match &choices {
        ChoicesFor::Groups(matches) => matches.len(),
        ChoicesFor::Party(rows) => rows.len(),
    };
    let groups = matches!(choices, ChoicesFor::Groups(_));
    let empty = words.trim().is_empty();
    let enter = choices.clone();
    let keys = kit::Keys::new(
        count,
        8,
        |root: &mut SplatRoot| &mut root.pages.encounters.results,
        move |root, at, _, cx| {
            enter.choose(root, at);
            cx.notify();
        },
    );
    let field = kit::TextField::search_for(
        name,
        words,
        name,
        format!("{name}…"),
        cx,
        move |root: &mut SplatRoot, words| {
            let state = &mut root.pages.encounters;
            if groups {
                words.clone_into(&mut state.group_words);
            } else {
                words.clone_into(&mut state.party_words);
            }
            state.results.reset();
            state.group_preview = None;
        },
    )
    .focus_selected(focus);
    let mut panel = kit::v_flex()
        .size_full()
        .gap(S)
        .child(keys.field(field, cx));
    if groups {
        panel = panel.child(kit::help("Add puts available members in the starting roster. For later copies the group for this encounter without changing starting XP."));
    } else {
        panel = panel.child(kit::help(splat_encounters_ui::encounters::PARTY_SOURCE));
        panel = match party {
            PartyButton::InRoster => panel.child(kit::status(&kit::Status::new(
                icons::OK,
                "Party in roster",
                colors().muted,
            ))),
            PartyButton::Add { blocked } => panel
                .child(
                    div().flex().child(
                        kit::Button::secondary("encounter-add-party", "Add party")
                            .icon(icons::PARTY)
                            .blocked(*blocked)
                            .on_click(kit::clicked(cx, |root| root.app.encounters.add_party())),
                    ),
                )
                .children(blocked.map(kit::help)),
            PartyButton::None => panel,
        };
    }
    if count == 0 {
        panel = panel.child(kit::secondary_text(match (groups, empty) {
            (true, true) => "No shared groups yet. Make one in Encounters → Groups.",
            (true, false) => crate::design::no_matches!("groups"),
            (false, true) => "No party members yet. Add a character in Party.",
            (false, false) => crate::design::no_matches!("party members"),
        }));
    } else {
        if let ChoicesFor::Groups(matches) = &choices
            && let Some((at, id)) = root.pages.encounters.group_preview
            && let Some(group) = matches.preview(at).filter(|group| group.id == id)
        {
            let details = kit::v_flex()
                .child(kit::body_text(group.name.clone()))
                .child(kit::secondary_text(group.member_summary()))
                .children(
                    group
                        .warnings
                        .iter()
                        .map(|warning| kit::secondary_text(warning.text.clone())),
                );
            panel = panel.child(
                div()
                    .h(Type::Small.line_px() * 6.0)
                    .child(kit::scroll_column("group-preview", details)),
            );
        }
        let list = keys.fill(
            "participant-results",
            if groups {
                "Matching groups"
            } else {
                "Matching party members"
            },
            root,
            kit::virtual_list::visible_rows(cx, move |_, at, _, cx| choices.row(at, cx)),
            cx,
        );
        panel = panel.child(div().flex_1().min_h_0().child(list));
    }
    (tabs, Some(panel))
}

#[derive(Clone)]
enum ChoicesFor {
    Groups(GroupMatches),
    Party(Arc<Vec<ResultRow>>),
}

impl ChoicesFor {
    fn choose(&self, root: &mut SplatRoot, at: usize) {
        match self {
            Self::Groups(matches) => root.app.encounters.add_saved_group(matches, at),
            Self::Party(rows) => {
                if let Some(row) = rows.get(at).filter(|row| row.unavailable.is_none()) {
                    root.app.encounters.set_party_member(row.id, !row.in_roster);
                }
            }
        }
    }

    fn row(&self, at: usize, cx: &mut Context<SplatRoot>) -> Option<Div> {
        let (name, detail, blocked, present) = match self {
            Self::Groups(matches) => {
                let (name, detail, blocked) = matches.row(at)?;
                (name, detail, blocked, false)
            }
            Self::Party(rows) => {
                let row = rows.get(at)?;
                (
                    row.name.clone(),
                    row.detail.clone(),
                    row.unavailable.clone(),
                    row.in_roster,
                )
            }
        };
        let preview = if let Self::Groups(matches) = self {
            matches.preview(at).map(|group| {
                let pick = (at, group.id);
                let complete = group.warnings.is_empty();
                let button = kit::Button::quiet(
                    ("participant-preview", at),
                    if complete { "Members" } else { "Who can join" },
                )
                .density(Density::Read)
                .name(format!("Who can join from {name}"));
                (if complete {
                    button
                } else {
                    button.icon(icons::WARN)
                })
                .on_click(kit::clicked(cx, move |root| {
                    let selected = &mut root.pages.encounters.group_preview;
                    *selected = (*selected != Some(pick)).then_some(pick);
                }))
            })
        } else {
            None
        };
        let later = if let Self::Groups(matches) = self {
            let matches = matches.clone();
            Some(
                kit::Button::quiet(("participant-later", at), "For later")
                    .density(Density::Read)
                    .name(format!("Copy {name} for later"))
                    .hint("Copy this group so it can join during play.")
                    .blocked(matches.copy_blocked(at))
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.encounters.copy_group_for_later(&matches, at);
                    })),
            )
        } else {
            None
        };
        let choices = self.clone();
        let action = if present {
            kit::h_flex()
                .gap(XS)
                .child(kit::status(&kit::Status::new(
                    icons::OK,
                    "In roster",
                    colors().muted,
                )))
                .child(
                    kit::IconButton::new(
                        ("participant-remove", at),
                        icons::REMOVE,
                        format!("Remove {name} from roster"),
                    )
                    .on_click(kit::clicked(cx, move |root| choices.choose(root, at))),
                )
        } else {
            div().flex_none().child(
                kit::Button::secondary(("participant-add", at), "Add")
                    .density(Density::Read)
                    .name(format!("Add {name}"))
                    .hint(detail.clone())
                    .blocked(blocked.clone())
                    .on_click(kit::clicked(cx, move |root| choices.choose(root, at))),
            )
        };
        Some(
            kit::h_flex()
                .gap(S)
                .py(XS)
                .child(
                    kit::v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(kit::text::one_line(Type::Strong, colors().text, name))
                        .child(kit::text::one_line(
                            Type::Small,
                            colors().muted,
                            blocked.unwrap_or(detail),
                        )),
                )
                .children(preview)
                .child(action)
                .children(later),
        )
    }
}
