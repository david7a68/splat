//! The draft picker stays above the panes, even when the left pane is closed.
use super::{comparison, planner, session};
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::sessions::Note;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, div,
    prelude::FluentBuilder as _,
};
use uuid::Uuid;

pub(super) const PICKER: &str = "draft-session";

pub(super) fn label(note: &Note) -> String {
    note.label()
}

fn picker(
    root: &mut SplatRoot,
    selected: Option<(Uuid, String)>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut picker = kit::Picker::new(
        PICKER,
        "Session picker",
        comparison::choices(root, None),
        cx,
    )
    .title()
    .choices_width(crate::gui::theme::READER_MEASURE)
    .placeholder("Choose a session")
    .search_name("Find a session")
    .shortcut("Ctrl+Shift+O")
    .blocked(
        root.app
            .sessions
            .gv_locked()
            .then_some(super::SWITCH_BLOCKED),
    )
    .on_search_pick(|root, pick, query, _, cx| {
        if let kit::Pick::Row(id) = pick {
            super::choose_draft(root, id);
            root.app.sessions.gv_show_match(id, query);
            cx.notify();
        }
        kit::Answer::Took
    });
    if let Some((id, words)) = selected {
        picker = picker.chosen(words, Some(id));
    }
    picker.into_any_element()
}

fn menu_id(id: Uuid) -> gpui::ElementId {
    gpui::ElementId::Name(format!("session-actions-{id}").into())
}

pub(super) fn menu_open(root: &SplatRoot, window: &gpui::Window, cx: &gpui::App) -> bool {
    root.app
        .sessions
        .gv_selected()
        .is_some_and(|id| kit::menu::is_open(&menu_id(id), window, cx))
}

fn action_menu(root: &mut SplatRoot, id: Uuid, cx: &mut Context<SplatRoot>) -> kit::MenuButton {
    let blocked = if root.app.sessions.gv_locked() {
        Some(super::SWITCH_BLOCKED)
    } else if root.app.sessions.gv_editing_details() {
        Some("Finish editing the session details first.")
    } else {
        None
    };
    let mut menu = kit::MenuButton::more(menu_id(id), "session-actions-button", "this session");
    if root
        .app
        .sessions
        .gv_played()
        .is_some_and(|active| active != id)
    {
        menu = menu.item(
            kit::MenuItem::new("Switch play to this session")
                .icon(icons::RUN)
                .blocked(root.app.sessions.play_blocked(Some(id)))
                .on_click(cx.listener(move |root, _, _, cx| {
                    if root.app.sessions.gv_selected() == Some(id)
                        && root.app.sessions.switch_play(id)
                    {
                        planner::enter_screen(root, id, cx);
                    }
                })),
        );
    }
    let revision = root.app.sessions.gv_notes_revision();
    menu.item(
        kit::MenuItem::new("Edit date…")
            .icon(icons::DAY)
            .blocked(blocked)
            .on_click(kit::clicked(cx, |root| root.app.sessions.gv_edit_date())),
    )
    .item(
        kit::MenuItem::new(root.app.sessions.delete_label(id))
            .blocked(blocked.or_else(|| root.app.sessions.delete_blocked(&root.app.timeline, id)))
            .rule_before()
            .removal()
            .on_click(kit::clicked(cx, move |root| {
                // A menu can outlive its note if a sync changes the selection.
                if root.app.sessions.gv_selected() == Some(id) {
                    root.app
                        .sessions
                        .delete_row(&root.app.timeline, id, revision);
                }
            })),
    )
}

fn new_button(compact: bool) -> kit::Button {
    kit::Button::quiet("session-new", "New")
        .opens_form()
        .when(!compact, |button| button.icon(icons::ADD))
        .when(compact, |button| button.compact())
        .name("New session")
        .hint("New session")
}

fn templates_button(compact: bool) -> kit::Button {
    kit::Button::quiet("session-templates", "Templates").when(compact, |button| button.compact())
}

fn party_button(compact: bool) -> kit::Button {
    kit::Button::quiet("session-show-party", "Show party")
        .when(compact, |button| button.compact())
        .when(!compact, |button| button.icon(icons::PARTY))
}

#[derive(PartialEq)]
pub(super) struct Inputs {
    page: Pixels,
    draft: std::ops::Range<Pixels>,
    title: String,
    party: Option<bool>,
    can_play: bool,
    settings: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Plan {
    compact: bool,
    idle: kit::title::HeaderPlan,
    live: kit::title::HeaderPlan,
    extra_rows: usize,
    idle_actions: Pixels,
}

impl Inputs {
    fn measure(&self, columns: &super::Columns, window: &gpui::Window) -> Plan {
        use crate::sessions::page::{
            RecordingStatus,
            gpui_facade::{MIC_HEARING, MIC_QUIET, MIC_WAITING},
        };
        let status = RecordingStatus::live();
        let detail = [MIC_WAITING, MIC_HEARING, MIC_QUIET]
            .map(|word| kit::measure::width(window, Type::Small, word))
            .into_iter()
            .fold(gpui::px(0.), Pixels::max);
        // Keep the clock and the longest normal microphone detail in the plan.
        // A warning and its actions may grow beyond this minimum.
        let microphone = kit::measure::icon_width(window, Type::Strong, status.icon)
            + XS
            + kit::measure::width(window, Type::Strong, &format!("{} 9:59:59", status.word))
            + S
            + session::recording_owner_width(window)
            + S
            + detail;
        let title = kit::menu::title_width(window, &self.title);
        let number = self.title.split_once(": ").map_or(title, |(number, _)| {
            kit::menu::title_width(window, &format!("{number}…"))
        });
        let gap = gpui::px(crate::design::ACTION_GAP);
        let menu = gap + kit::IconButton::SIZE;
        let trigger = session::record_button().width(window) + theme::HAIRLINE_WIDTH * 2.;
        let record = trigger
            + menu
            + if self.settings {
                S + session::settings_link().width(window)
            } else {
                gpui::px(0.)
            };
        let show_party_live = self.party == Some(false);
        let widths = |compact: bool, live: bool| {
            let head = XS + kit::IconButton::SIZE + XS + new_button(compact).width(window);
            let templates = templates_button(compact);
            let lead = kit::title::HeaderWidths::lead(&templates);
            let mut tools = templates.width(window);
            if show_party_live || (!live && self.party.is_none()) {
                tools += gap + party_button(compact).width(window);
            }
            if self.can_play {
                let play = |returning| {
                    planner::play_action(returning, compact)
                        .when(compact, |button| button.compact())
                        .width(window)
                };
                tools += gap
                    + if live {
                        play(true)
                    } else {
                        play(true).max(play(false))
                    };
            }
            let last = if live {
                microphone
                    + S
                    + session::stop_button(compact).width(window)
                    + theme::HAIRLINE_WIDTH * 2.
                    + menu
            } else {
                record
            };
            kit::title::HeaderWidths {
                heading: title + head,
                minimum: number + head,
                lead,
                tools,
                last,
            }
        };
        // With no left column the header spans the page. Consent needs
        // Record’s centre inside the draft, not the More button after it.
        let mut draft = self.draft.clone();
        let mut compact_end = self.page;
        if draft.start == gpui::px(0.) {
            // The extra Show party action can push More beyond the scrollbar.
            // Keep the ordinary recording row stable when the left panel opens.
            let [_, _, editor, after] = columns.menu_columns(self.page);
            if show_party_live && after.is_empty() {
                compact_end = editor.end;
            }
            draft.end = if self.settings {
                self.page
            } else {
                draft.end - super::plan::menu_lane() + trigger / 2. + menu
            };
        }
        choose(self.page, &draft, compact_end, widths)
    }
}

/// Only the draft can hold recording consent. The live row can use the whole page.
fn choose(
    page: Pixels,
    draft: &std::ops::Range<Pixels>,
    compact_end: Pixels,
    widths: impl Fn(bool, bool) -> kit::title::HeaderWidths,
) -> Plan {
    let idle_width = draft.end.min(page);
    let measure = |compact, recording: kit::title::HeaderWidths| {
        let ready = widths(compact, false);
        let idle = ready.plan(
            idle_width,
            if draft.start > gpui::px(0.) {
                idle_width
            } else {
                page
            },
        );
        let live = recording.plan(page, page);
        let extra_rows = idle
            .extra_rows()
            .max(live.extra_rows() + usize::from(recording.last > page));
        let idle_actions = if idle == kit::title::HeaderPlan::BesideTitle {
            ready.last
        } else {
            ready.tools + gpui::px(crate::design::ACTION_GAP) + ready.last
        };
        Plan {
            compact,
            idle,
            live,
            extra_rows,
            idle_actions,
        }
    };
    let full = widths(false, true);
    if full.minimum + XS + full.tools > page || full.last > page {
        return measure(true, widths(true, true));
    }
    // A spare header line can push the second day of a journey below the plan.
    // Use the shorter controls if both recording states then fit in one line.
    let normal = measure(false, full);
    if normal.extra_rows > 0 {
        let live = widths(true, true);
        let compact = measure(true, live);
        if compact.extra_rows == 0 && live.plan(compact_end, page) == kit::title::HeaderPlan::Inline
        {
            return compact;
        }
    }
    normal
}

#[test]
fn session_header_wrap_points() {
    use gpui::px;
    use kit::title::{HeaderPlan, HeaderWidths};
    for party in [None, Some(false), Some(true)] {
        // Two states with different normal actions. The automatic bar
        // replaces Show party when recording starts play.
        let widths = |compact: bool, live: bool| {
            let show = !party.unwrap_or(live);
            HeaderWidths {
                heading: px(300.),
                minimum: px(192.),
                lead: if compact { theme::L - XS } else { S },
                tools: px(if compact { 152. } else { 220. }) + if show { px(108.) } else { px(0.) },
                last: px(if !live {
                    124.
                } else if compact {
                    456.
                } else {
                    550.
                }),
            }
        };
        for lookup in [px(0.), theme::PANEL_MIN_WIDTH] {
            for comparison in [px(0.), theme::PANEL_MIN_WIDTH + theme::L] {
                // Enumerate every whole pixel, including both sides of each
                // wrap, across changes to the draft edge and the page edge.
                for width in 454..=1920 {
                    let page = px(width as f32) - lookup;
                    if page < px(454.) {
                        continue;
                    }
                    let draft = comparison..(comparison + theme::LIST_MEASURE).min(page);
                    let plan = choose(page, &draft, page, widths);
                    let expected = |live: bool| {
                        let w = widths(plan.compact, live);
                        let end = if live { page } else { draft.end };
                        let under = if live || comparison == px(0.) {
                            page
                        } else {
                            end
                        };
                        let all = w.tools + XS + w.last;
                        if w.heading + w.lead + all <= end {
                            HeaderPlan::Inline
                        } else if all <= end {
                            HeaderPlan::Below
                        } else if w.minimum + XS + w.tools <= under {
                            HeaderPlan::BesideTitle
                        } else {
                            HeaderPlan::Separate
                        }
                    };
                    assert_eq!(
                        (plan.idle, plan.live),
                        (expected(false), expected(true)),
                        "header at {width}, Lookup {lookup:?}, comparison {comparison:?}, party {party:?}"
                    );
                }
            }
        }
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    columns: &super::Columns,
    page: Pixels,
    folder_missing: bool,
    window: &mut gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let sessions = &mut root.app.sessions;
    let live = sessions.recording();
    let templates = sessions.gv_templates_shown();
    let form = sessions.gv_form_heading();
    let editing = !templates && sessions.gv_editing_details();
    let title_edit = editing && !sessions.gv_date_only();
    let locked = sessions.gv_locked();
    let browsing = !templates
        && !folder_missing
        && (form.is_none() || editing)
        && !sessions.gv_notes().is_empty();
    let selected = sessions
        .gv_selected()
        .and_then(|id| sessions.gv_note_of(id))
        .map(|note| (note.id, label(note)));
    let id = selected.as_ref().map(|(id, _)| *id);
    let can_play = browsing && sessions.gv_has_draft();
    let record = (live || (browsing && id.is_some()))
        .then(|| sessions.gv_record_control(&root.app.processing));
    let plan = selected.as_ref().filter(|_| browsing).map(|(_, title)| {
        let inputs = Inputs {
            page,
            draft: columns.draft.clone(),
            title: title.clone(),
            party: if root.app.party.has_members() {
                sessions.party_bar
            } else {
                Some(true)
            },
            can_play,
            settings: matches!(
                record,
                Some(crate::sessions::page::gpui_facade::RecordControl::Record {
                    blocked: Some(_)
                })
            ),
        };
        let cached = &mut root.pages.sessions.header;
        if let Some((previous, plan)) = cached
            && *previous == inputs
        {
            return *plan;
        }
        let plan = inputs.measure(columns, window);
        *cached = Some((inputs, plan));
        plan
    });
    let compact = plan.is_some_and(|plan| plan.compact);
    let split = plan.is_some_and(|plan| plan.extra_rows > 0);
    let new = (browsing && !title_edit).then(|| {
        new_button(compact)
            .blocked(locked.then_some(super::SWITCH_BLOCKED))
            .on_click(kit::clicked(cx, super::new_item))
    });
    let mut actions = Vec::new();
    if templates && !sessions.gv_new_template_open() {
        actions.push(
            kit::Button::secondary("template-new", "New template")
                .opens_form()
                .icon(icons::ADD)
                .on_click(kit::clicked(cx, super::new_item))
                .into(),
        );
    }
    if !templates {
        actions.push(
            templates_button(compact)
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.gv_show_templates();
                }))
                .into(),
        );
    }
    if sessions.party_hidden {
        actions.push(
            party_button(compact)
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.party_bar = Some(true);
                }))
                .into(),
        );
    }
    let record = record.map(|control| {
        kit::title::Action::from(session::record_control(root, control, compact, window, cx))
    });
    if templates {
        let count = root.app.sessions.gv_templates().len();
        let context = (count > 0 && !folder_missing)
            .then(|| crate::design::count(count, "template", "templates").into());
        actions.extend(record);
        return kit::page_header("Templates", context, actions).into_any_element();
    }
    if let Some(id) = id.filter(|_| can_play) {
        actions.push(
            planner::play_button(root, id, compact, cx)
                .when(compact, |button| button.compact())
                .into(),
        );
    }
    let beside_title = plan
        .filter(|plan| {
            !title_edit
                && (if live { plan.live } else { plan.idle }) == kit::title::HeaderPlan::BesideTitle
        })
        .map(|_| kit::title::action_group(std::mem::take(&mut actions)));
    actions.extend(record);
    let editable = id.filter(|_| browsing);
    if let Some(id) = editable {
        let menu = action_menu(root, id, cx);
        actions.push(kit::layer::column_menu(menu, columns.menu_columns(page)).into());
    }

    let title = if title_edit {
        super::form::fields(root, cx)
    } else if browsing {
        picker(root, selected, cx)
    } else {
        let words = selected
            .filter(|_| locked)
            .map_or_else(|| form.unwrap_or("Session").to_owned(), |(_, words)| words);
        kit::text::one_line(Type::Title, colors().text, words.clone())
            .id("session-title")
            .with_tooltip(words)
            .into_any_element()
    };
    let heading = kit::h_flex()
        .min_h(Density::Glance.control())
        .min_w_0()
        .gap(XS)
        .child(
            div()
                .min_w_0()
                .when(title_edit, |slot| slot.flex_1())
                .child(title),
        )
        .children(editable.filter(|_| !title_edit).map(|_| {
            kit::IconButton::new("session-rename", icons::EDIT, "Rename session")
                .hint("Edit title and number")
                .blocked(locked.then_some(super::SWITCH_BLOCKED))
                .on_click(kit::clicked(cx, |root| root.app.sessions.gv_edit_details()))
        }))
        .children(new)
        .children(beside_title)
        .when(split, |line| line.w_full())
        .when(title_edit, |line| {
            line.flex_1()
                .min_w(crate::gui::theme::PANEL_MIN_WIDTH.min(page))
        })
        .max_w_full();
    let draft = plan
        .filter(|_| !live && columns.draft.start > gpui::px(0.))
        .map(|plan| (columns.draft.end - columns.draft.start, plan.idle_actions));
    kit::title::planned_header(
        heading,
        actions,
        draft,
        plan.map_or(0, |plan| plan.extra_rows),
    )
    .into_any_element()
}
