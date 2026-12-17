//! Parts the Encounters page's views share: the page's acts with the campaign, text measures,
//! footer lines, a row's `⋯` menu and a row's second line.
use crate::campaigns::Campaigns;
use crate::gui::theme::{self, Density, L, S, Type, TypeExt, XS, colors};
use crate::gui::{SplatRoot, icons, kit, links};
use crate::persistence::Campaign;
use crate::state_context::StateContext;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Hsla, InteractiveElement, IntoElement,
    ParentElement, Pixels, SharedString, Styled, Window, div, px,
};
use splat_encounters_ui::encounters::Encounters;
use splat_encounters_ui::encounters::model::{
    ChangesOf, GroupAt, Line, MemberAct, MemberTarget, NarrowPane, NoteField, RosterAct, RowMove,
    SaveTarget,
};

/// The paged pickers keep the active result under the search field's keyboard.
pub(super) fn picker_keys(
    field: kit::TextField,
    id: ElementId,
    count: usize,
    pick: impl Fn(&mut SplatRoot, usize) + 'static,
    cx: &mut Context<SplatRoot>,
) -> kit::TextField {
    let root = cx.weak_entity();
    let owner = id.clone();
    field
        .list_keys(move |event, _, cx| {
            if count == 0 || event.keystroke.modifiers.modified() {
                return;
            }
            let delta = match event.keystroke.key.as_str() {
                "up" => -1,
                "down" => 1,
                _ => return,
            };
            let _ = root.update(cx, |root, cx| {
                let next = active_choice(root, &owner, count)
                    .saturating_add_signed(delta)
                    .min(count - 1);
                root.pages.encounters.choice = Some((owner.clone(), next));
                root.pages.encounters.reveal_choice.set(true);
                cx.stop_propagation();
                cx.notify();
            });
        })
        .on_enter(kit::on_act(cx, move |root| {
            if count > 0 {
                pick(root, active_choice(root, &id, count));
            }
        }))
}

pub(super) fn active_choice(root: &SplatRoot, id: &ElementId, count: usize) -> usize {
    root.pages
        .encounters
        .choice
        .as_ref()
        .filter(|(key, at)| key == id && *at < count)
        .map_or(0, |(_, at)| *at)
}

/// An encounter and each of its groups have their own note and typing history.
pub(super) fn notes(
    root: &mut SplatRoot,
    field: &NoteField,
    label: &'static str,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> kit::NoteEditor {
    let owner = field.owner;
    let links = links::note_links(root, cx, links::Host::Encounter(field.file.id()));
    let (_, handle) = root.pages.encounters.notes.entry(owner).or_insert_with(|| {
        (
            field.watch.clone(),
            kit::NoteHandle::new(placeholder, window, cx),
        )
    });
    let (on_edit, on_step) = (cx.weak_entity(), cx.weak_entity());
    kit::NoteEditor::new(
        ElementId::Name(format!("encounter-notes:{owner}").into()),
        field.snapshot.clone(),
        links,
    )
    .handle(handle)
    .name(label)
    .document(field.file.clone())
    .file(std::path::Path::new(field.file.path()))
    .on_note_link(crate::gui::pages::sessions::note::follow_link(
        Some(field.file.clone()),
        cx,
    ))
    .on_edit(move |edit, base, _, cx| {
        on_edit
            .update(cx, |root, cx| {
                cx.notify();
                root.app.encounters.edit_notes(owner, |body| {
                    Some(kit::EditAnswer {
                        applied: Some(body.edit(base, edit)),
                        now: body.snapshot(),
                    })
                })
            })
            .ok()
            .flatten()
    })
    .on_step(move |back, _, cx| {
        on_step
            .update(cx, |root, cx| {
                cx.notify();
                root.app.encounters.edit_notes(owner, |body| {
                    body.step(back)?;
                    Some(body.snapshot())
                })
            })
            .ok()
            .flatten()
    })
}

pub(super) fn save_button(root: &SplatRoot, target: SaveTarget, primary: bool) -> kit::Button {
    let (id, label) = match target {
        SaveTarget::Creature => ("creature-save", "Save creature"),
        SaveTarget::Encounter => ("encounter-save", "Save encounter"),
        SaveTarget::Group => ("group-save", "Save group"),
    };
    let owner = super::save_target(root) == Some(target);
    kit::Button::primary_when(primary && owner, id, label).key_when("Ctrl+S", owner)
}

/// Keep the state and Discard with Save, outside the pane's scrolling fields.
pub(super) fn pinned_save_row(state: Div, actions: impl IntoElement) -> Div {
    kit::wrapping_row()
        .items_center()
        .gap(XS)
        .min_h(Density::Read.control())
        .child(state.min_w_0())
        .child(div().ml_auto().child(actions))
}

/// Review a staged choice without accepting it or changing any other draft.
pub(super) fn pending(root: &SplatRoot) -> Option<(Option<ChangesOf>, String, String)> {
    use splat_encounters_ui::encounters::model::change_loot_key;
    let state = &root.pages.encounters;
    let effect = |key: &str| state.other_effects.get(key).is_some_and(|s| !s.is_empty());
    let loot = |key: &str| {
        state
            .loot
            .get(key)
            .is_some_and(super::loot::LootState::pending)
    };
    if let Some((of, key, name)) = root
        .app
        .encounters
        .pending_choice(|key| effect(key) || loot(&change_loot_key(key)))
    {
        if effect(&key) {
            return Some((Some(of), key, format!("effect for {name}")));
        }
        return Some((Some(of), change_loot_key(&key), format!("loot for {name}")));
    }
    if root.app.encounters.group_open().is_some() {
        return None;
    }
    let key = root.app.encounters.encounter_loot_owner()?;
    loot(&key).then_some((None, key, "unfinished loot".to_owned()))
}

pub(super) fn editor_state(
    root: &SplatRoot,
    status: &crate::design::save_row::SaveWord,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let pending = pending(root);
    let show = pending.is_none()
        || root
            .app
            .encounters
            .group_open()
            .unwrap_or_else(|| root.app.encounters.encounter_dirty());
    let mut row = kit::manual_save_row("encounter-draft-scope", show.then_some(*status))
        .flex_wrap()
        .gap(S);
    if let Some((of, key, name)) = pending {
        row = row.child(
            kit::Button::quiet("review-encounter-choice", format!("Review {name}"))
                .density(theme::Density::Read)
                .icon(icons::EDIT)
                .fit()
                .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                    root.app.encounters.show_narrow_pane(NarrowPane::Roster);
                    if let Some(of) = &of {
                        root.app.encounters.close_form();
                        match of {
                            ChangesOf::Row(slot) => toggle_row(root, slot),
                            ChangesOf::Member(target) => toggle_member(root, *target),
                        }
                        root.pages.encounters.reveal = None;
                    }
                    if let Some(loot) = root.pages.encounters.loot.get_mut(&key) {
                        loot.review();
                    }
                    root.pages.encounters.review_choice = Some(key.clone());
                })),
        );
    }
    row
}

/// Check the form keys both when drawing actions and at the press. A keyboard
/// action can arrive before the next frame or draft checkpoint.
pub(super) fn guard_group_choices(root: &mut SplatRoot) {
    let state = &root.pages.encounters;
    root.app.encounters.guard_group_choices(|key| {
        state
            .other_effects
            .get(key)
            .is_some_and(|words| !words.is_empty())
            || state
                .loot
                .get(&super::change_loot_key(key))
                .is_some_and(super::loot::LootState::pending)
    });
}

/// Run `act` on the page's state with the active campaign and the state context, in a pass of its
/// own (`StateContext::begin_pass`), for the state methods that start a read in the background.
/// Nothing runs with no campaign.
pub(super) fn with_page(
    root: &mut SplatRoot,
    act: impl FnOnce(&mut Encounters, &StateContext, &Campaign, &Campaigns),
) {
    guard_group_choices(root);
    let SplatRoot { app, ctx, .. } = root;
    let Some(active) = app.campaigns.active_campaign() else {
        return;
    };
    ctx.begin_pass();
    act(&mut app.encounters, ctx, &active, &app.campaigns);
}

/// A click handler that runs `act` on the page (`with_page`) and draws again.
pub(super) fn on_page(
    cx: &mut Context<SplatRoot>,
    act: impl Fn(&mut Encounters, &StateContext, &Campaign, &Campaigns) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |root: &mut SplatRoot, _: &ClickEvent, _, cx| {
        with_page(root, |page, ctx, active, campaigns| {
            act(page, ctx, active, campaigns)
        });
        cx.notify();
    })
}

/// Use the same limit before the first measurement and after a resize.
pub(super) fn editor_limit(add_width: Pixels) -> Pixels {
    theme::FORM_WIDTH + theme::LIST_MEASURE + theme::XXL + S + theme::SCROLL_BAR_WIDTH + add_width
}

/// Both editors keep their header, panes and results in one Undo scope.
pub(super) fn editor_frame(
    (editor_id, footer_id): (&'static str, kit::messages::Footer),
    root: &SplatRoot,
    head: Div,
    body: AnyElement,
    (lines, receipt): (Vec<Line>, Option<AnyElement>),
    add_width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let height = root.pages.encounters.body_height.clone();
    let scope = kit::UndoScope::new(editor_id);
    let mut footer_lines = footer(footer_id, &scope, lines, cx);
    footer_lines.extend(receipt);
    let header = kit::v_flex().child(head).child(kit::rule());
    let editor = div()
        .size_full()
        .pt(S)
        .relative()
        .child(body)
        .child(kit::on_prepaint(move |bounds, window, _| {
            if height.replace(bounds.size.height) != bounds.size.height {
                window.refresh();
            }
        }));
    div()
        .size_full()
        .relative()
        .max_w(editor_limit(add_width))
        .min_w_0()
        .overflow_hidden()
        .child(room_probe(root.pages.encounters.room.clone()))
        .child(kit::Pane::editor(editor_id, &scope, header, editor).messages(footer_lines))
        .into_any_element()
}

/// The narrow encounter and group editors share pane selection. An encounter also shows
/// its difficulty at the end of the tab row.
pub(super) fn narrow_panes(
    root: &SplatRoot,
    (id, list, add): (&'static str, &'static str, &'static str),
    count: usize,
    (list_pane, add_pane): (AnyElement, AnyElement),
    summary: Option<Div>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let pane = root.app.encounters.narrow_pane();
    let list = if count == 0 {
        list.to_owned()
    } else {
        format!("{list} {}", crate::design::count(count, "", ""))
    };
    let tabs = kit::Segmented::new(
        id,
        [list, add.to_owned()],
        usize::from(pane == NarrowPane::Add),
    )
    .on_select(kit::on_edit(cx, |root, at: &usize| {
        root.app.encounters.show_narrow_pane(if *at == 0 {
            NarrowPane::Roster
        } else {
            NarrowPane::Add
        });
    }));
    let header = match summary {
        Some(summary) => kit::h_flex()
            .gap(L)
            .child(tabs)
            .child(div().flex_1())
            .child(summary),
        None => div().flex().child(tabs),
    };
    kit::tabs::scope(kit::v_flex(), id)
        .size_full()
        .gap(XS)
        .child(header)
        .child(div().flex_1().min_h_0().child(match pane {
            NarrowPane::Roster => list_pane,
            NarrowPane::Add => add_pane,
        }))
        .into_any_element()
}

/// A pane's footer lines (`design::outcome::plain`) as kit messages
/// (`kit::messages::lines`); each press goes to `Encounters::footer_press` with its ticket.
pub(super) fn footer(
    id: kit::messages::Footer,
    scope: &kit::UndoScope,
    lines: Vec<Line>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    kit::messages::lines(
        id,
        scope,
        lines,
        kit::messages::handler(cx, |root: &mut SplatRoot, press, _, cx| {
            if let splat_encounters_ui::encounters::FooterPress::ReplaceMissing(shown) = press.id {
                if let Some(key) = root.app.encounters.replacement_key(shown) {
                    root.app.encounters.show_narrow_pane(NarrowPane::Roster);
                    root.app.encounters.close_form();
                    toggle_row(root, &key);
                    cx.notify();
                }
                return;
            }
            with_page(root, |page, ctx, active, campaigns| {
                page.footer_press(ctx, press, active, campaigns)
            });
            cx.notify();
        }),
    )
}

/// A row's quiet `⋯` menu, named for the row (`More actions for <name>`).
pub(super) fn row_menu(id: impl Into<ElementId>, name: &str, items: Vec<kit::MenuItem>) -> Div {
    let id: ElementId = id.into();
    let trigger_id = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "button".into());
    let mut menu = kit::MenuButton::more(id, trigger_id, name);
    for item in items {
        menu = menu.item(item);
    }
    div().flex_none().child(menu)
}

/// The paused fight may wrap. Never elide the save time behind an action.
pub(super) fn detail_line(detail: &str, status: bool) -> Div {
    kit::flex_row()
        .items_start()
        .min_w_0()
        .children(status.then(|| small_icon(icons::RUN, colors().muted).mr(XS)))
        .child(
            kit::secondary_text(detail.replace(" · ", "\u{a0}· "))
                .flex_1()
                .min_w_0(),
        )
}

/// An icon at `Small`'s size.
pub(super) fn small_icon(glyph: &'static str, color: Hsla) -> Div {
    kit::icon(glyph, Type::Small, color)
}

/// Small muted words that wrap: a reason or a help line in a list.
pub(super) fn reason(words: impl Into<SharedString>) -> Div {
    kit::secondary_text(words)
}

/// The side owns the choice, including when a row overrides its default side.
pub(super) fn hostility(
    root: &SplatRoot,
    id: String,
    group: Option<GroupAt>,
    side: &str,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::Checkbox> {
    let hostile = root.app.encounters.hostility(group, side)?;
    let side = side.to_owned();
    Some(
        kit::Checkbox::new(
            ElementId::Name(format!("{id}:hostile").into()),
            format!(
                "All members of {} are hostile to the party",
                crate::design::reader::human_label(&side)
            ),
            hostile,
        )
        .on_click(kit::clicked(cx, move |root| {
            root.app.encounters.set_hostility(group, &side, !hostile);
        })),
    )
}

/// A side choice: Party, Enemies, the encounter's other sides and
/// `Other…`, which opens a field for a new side's name. `id` keys it; `name` names it. The field
/// keeps the DM's words while they type and takes the keyboard only as it opens; Enter or
/// leaving it makes the words one side, and Escape closes it with no change.
pub(super) fn side_choice(
    root: &SplatRoot,
    (id, name): (String, &'static str),
    side: &str,
    sides: &[String],
    on_pick: impl Fn(&mut SplatRoot, &str) + Clone + 'static,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let mut named: Vec<String> = vec!["party".to_owned(), "enemies".to_owned()];
    for other in sides {
        if !named.contains(other) {
            named.push(other.clone());
        }
    }
    if !named.iter().any(|known| known == side) && !side.trim().is_empty() {
        named.push(side.to_owned());
    }
    let other = root
        .pages
        .encounters
        .other_side
        .as_ref()
        .filter(|(owner, _)| owner == &id);
    let chosen = Some(other.is_none().then(|| side.to_owned()));
    let options = kit::menu::side_options(named)
        .map(|(side, words)| (Some(side), words))
        .chain([(None, "Other…".to_owned())]);
    let (pick, open_id) = (on_pick.clone(), id.clone());
    let mut row = kit::wrapping_row().gap(theme::S).child(
        kit::Dropdown::keyed(ElementId::Name(id.clone().into()), name, options, chosen)
            .width(px(144.0))
            .density(theme::Density::Read)
            .on_select(kit::on_edit(
                cx,
                move |root, choice: &Option<String>| match choice {
                    Some(side) => {
                        root.pages.encounters.other_side = None;
                        pick(root, side);
                    }
                    None => {
                        root.pages.encounters.other_side = Some((open_id.clone(), String::new()));
                        root.pages.encounters.other_focus.set(true);
                    }
                },
            )),
    );
    if let Some((_, text)) = other {
        // A late blur must never accept another row's words.
        let owner = id.clone();
        let send = move |root: &mut SplatRoot| {
            let Some((_, words)) = root
                .pages
                .encounters
                .other_side
                .take_if(|(key, _)| *key == owner)
            else {
                return;
            };
            let words = words.trim();
            if !words.is_empty() {
                on_pick(root, words);
            }
        };
        let blur = send.clone();
        row = row.child(
            kit::TextField::new(ElementId::Name(format!("{id}:other").into()), text.clone())
                .name(format!("Other side for {name}"))
                .placeholder("Side name")
                .width(px(96.0))
                .focus(root.pages.encounters.other_focus.take())
                .on_change(cx.listener(move |root: &mut SplatRoot, words: &str, _, _| {
                    if let Some((owner, text)) = &mut root.pages.encounters.other_side
                        && *owner == id
                    {
                        words.clone_into(text);
                    }
                }))
                .on_enter(kit::on_act(cx, send))
                .on_blur(kit::on_act(cx, blur))
                .on_escape(kit::on_act(cx, |root| {
                    root.pages.encounters.other_side = None;
                })),
        );
    }
    row
}

/// An empty layer over its parent that keeps the width its parent is laid out at in `room`,
/// and draws again when it changed: an editor's narrow layout follows the room it has (beside
/// Lookup, inside the session plan).
pub(super) fn room_probe(
    room: std::rc::Rc<std::cell::Cell<Option<Pixels>>>,
) -> impl gpui::IntoElement {
    kit::on_prepaint(move |bounds, window, _| {
        let width = bounds.size.width;
        if room
            .get()
            .is_none_or(|old| (f32::from(old) - f32::from(width)).abs() > 0.5)
        {
            room.set(Some(width));
            window.refresh();
        }
    })
}

/// Open or close a roster row's form (its fields and Changes, or a missing creature's
/// replacement): the one act behind its Edit, its menu's Edit and its change link. A form it
/// opens comes into view in the next frame (`take_reveal`).
pub(super) fn toggle_row(root: &mut SplatRoot, key: &str) {
    root.pages.encounters.switching = root.app.encounters.has_open_form();
    root.app.encounters.toggle_row(key);
    root.pages.encounters.reveal = Some(ChangesOf::Row(key.to_owned()));
}

/// Open or close a group member's Changes or replacement, as `toggle_row` does for a row.
pub(super) fn toggle_member(root: &mut SplatRoot, target: MemberTarget) {
    root.pages.encounters.switching = root.app.encounters.has_open_form();
    root.app.encounters.toggle_member(target);
    root.pages.encounters.reveal = Some(ChangesOf::Member(target));
}

/// Show the inline count together with the form. For a replacement, show the picker itself
/// so a long fault above it cannot push it out of view. The editor
/// ends the reveal once its rows are built (`reveal_drawn`), so it acts in one frame.
pub(super) fn revealed_form(
    root: &SplatRoot,
    form: &ChangesOf,
    element: impl IntoElement,
) -> gpui::AnyElement {
    let align = (!root.pages.encounters.switching
        && root.pages.encounters.reveal.as_ref() == Some(form))
    .then_some(kit::reveal::Align::Least);
    kit::reveal::revealed(element, align)
}

/// After the editor's rows are built: the reveal a press asked for has acted.
pub(super) fn reveal_drawn(root: &mut SplatRoot) {
    root.pages.encounters.review_choice = None;
    root.pages.encounters.reveal = None;
    root.pages.encounters.switching = false;
    root.pages.encounters.focus_row = None;
    root.pages.encounters.added_row = None;
}

/// Before the editor draws the draft `owner` (`group`: a group's id, else an encounter
/// draft's): the roster pane's scroll is that draft's, so another draft starts at the top.
pub(super) fn scroll_owner(root: &mut SplatRoot, group: bool, owner: u128, narrow: bool) {
    let pending = pending(root);
    let state = &mut root.pages.encounters;
    state.pending_row = pending.and_then(|(target, _, words)| Some((target?, words)));
    state.added_row = root.app.encounters.take_added_row(narrow);
    state.focus_row = root.app.encounters.take_row_focus();
    if state.roster_owner != Some((group, owner)) {
        state.row_tops.borrow_mut().clear();
        state.roster_owner = Some((group, owner));
        state.group_words.clear();
        state.party_words.clear();
        state.group_preview = None;
        state.group_list = None;
        root.ctx.set(super::editor::PARTY_OPEN, false);
        state
            .roster_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        super::filter::reset(root);
    }
}

pub(super) fn empty_roster(groups: bool) -> Div {
    reason(if groups {
        "Add a creature from the search or choose a saved group."
    } else {
        "Add a creature from the search."
    })
}

pub(super) fn facts_line(
    parts: &[(String, crate::design::Color, bool)],
    missing: Option<&(&'static str, crate::design::Color, Option<String>)>,
    more: bool,
) -> Div {
    let c = colors();
    let mut line = kit::flex_row()
        .flex_wrap()
        .items_baseline()
        .min_w_0()
        .ty(Type::Small)
        .text_color(c.muted);
    for (at, (words, color, bloodied)) in parts.iter().enumerate() {
        let mut part_line = kit::flex_row().items_baseline().min_w_0();
        // A missing creature's fault: its mark before its words (`⚠ Not found. …`).
        if let Some((icon, fault_color, _)) = missing
            && at + 1 == parts.len()
        {
            part_line =
                part_line.child(small_icon(icon, crate::gui::theme::color(*fault_color)).mr(XS));
        }
        if *bloodied {
            part_line = part_line.child(kit::status(&kit::Status::new(
                icons::BLOODIED,
                words.clone(),
                c.hp.bloodied,
            )));
        } else {
            let part = div().text_color(crate::gui::theme::color(*color));
            #[cfg(test)]
            let part = kit::shown_text(part, words);
            part_line = part_line.child(part.child(words.clone()));
        }
        if at + 1 < parts.len() || more {
            part_line = part_line.child(div().child(" · ").flex_none());
        }
        line = line.child(part_line);
    }
    line
}

/// The index is only for drawing the drop marker. Both ends of the move
/// are looked up by identity in the same live draft at the time of the press.
#[derive(Clone)]
pub(super) struct RowOrder {
    owner: uuid::Uuid,
    at: usize,
    of: ChangesOf,
    open: bool,
}

impl RowOrder {
    pub(super) fn new(owner: uuid::Uuid, at: usize, of: ChangesOf, open: bool) -> Self {
        Self {
            owner,
            at,
            of,
            open,
        }
    }

    /// One control for the whole form. Keep focus on the row across moves.
    pub(super) fn edit_button(
        &self,
        root: &SplatRoot,
        id: ElementId,
        key: &str,
        edit: (&'static str, String),
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> kit::Button {
        let handle = kit::focus::own_handle(&id, window, cx);
        if root.pages.encounters.focus_row.as_deref() == Some(key) {
            window.focus(&handle, cx);
        }
        let row = self.clone();
        let (label, name) = if self.open {
            ("Done", "Done with changes".to_owned())
        } else {
            edit
        };
        kit::Button::quiet(id, label)
            .name(name)
            .track(&handle)
            .hint("Alt+Up or Alt+Down moves this row.")
            .density(theme::Density::Read)
            .on_click(kit::clicked(cx, move |root| row.toggle(root)))
    }

    fn apply(&self, root: &mut SplatRoot, movement: RowMove<&Self>) {
        let page = &mut root.app.encounters;
        if page.row_owner(&self.of) != Some(self.owner) {
            return;
        }
        match &self.of {
            ChangesOf::Row(key) => page.roster_act(
                key,
                RosterAct::Move(match movement {
                    RowMove::Up => RowMove::Up,
                    RowMove::Down => RowMove::Down,
                    RowMove::Onto(other) => {
                        let ChangesOf::Row(target) = &other.of else {
                            return;
                        };
                        RowMove::Onto(target.clone())
                    }
                }),
            ),
            ChangesOf::Member(member) => page.member_act(
                *member,
                MemberAct::Move(match movement {
                    RowMove::Up => RowMove::Up,
                    RowMove::Down => RowMove::Down,
                    RowMove::Onto(other) => {
                        let ChangesOf::Member(target) = &other.of else {
                            return;
                        };
                        RowMove::Onto(*target)
                    }
                }),
            ),
        }
    }

    fn toggle(&self, root: &mut SplatRoot) {
        if root.app.encounters.row_owner(&self.of) != Some(self.owner) {
            return;
        }
        match &self.of {
            ChangesOf::Row(key) => toggle_row(root, key),
            ChangesOf::Member(target) => toggle_member(root, *target),
        }
    }

    pub(super) fn menu(
        &self,
        edit_word: Option<&'static str>,
        creature: Option<uuid::Uuid>,
        first: bool,
        last: bool,
        cx: &mut Context<SplatRoot>,
    ) -> Vec<kit::MenuItem> {
        let mut items = Vec::new();
        if let Some(word) = edit_word.filter(|_| !self.open) {
            let edit = self.clone();
            items.push(
                kit::MenuItem::new(word).on_click(kit::clicked(cx, move |root| edit.toggle(root))),
            );
        }
        if let Some(id) = creature {
            items.push(
                kit::MenuItem::new("Open in Lookup").on_click(kit::clicked(cx, move |root| {
                    root.app.encounters.peek = Some(id)
                })),
            );
        }
        for (up, edge) in [(true, first), (false, last)] {
            let row = self.clone();
            items.push(kit::key_list::move_at_edge(up, edge).on_click(kit::clicked(
                cx,
                move |root| {
                    row.apply(root, if up { RowMove::Up } else { RowMove::Down });
                },
            )));
        }
        items
    }

    pub(super) fn description(
        &self,
        name: &str,
        mut facts: Div,
        changed: Option<&str>,
        change_id: ElementId,
        cx: &mut Context<SplatRoot>,
    ) -> gpui::Stateful<Div> {
        if let Some(word) = changed {
            let row = self.clone();
            facts = facts
                .child(small_icon(icons::CHANGED, colors().muted).mr(XS))
                .child(
                    kit::Link::new(change_id, word.to_owned())
                        .small()
                        .on_click(kit::clicked(cx, move |root| row.toggle(root))),
                );
        }
        let label = format!("Drag row {}", self.at + 1);
        let text = kit::v_flex()
            .id(ElementId::Name(format!("roster-drag:{:?}", self.of).into()))
            .flex_1()
            .min_w_0()
            .child(kit::text::one_line(
                Type::Strong,
                colors().text,
                name.to_owned(),
            ))
            .child(facts);
        kit::target(
            kit::drag::source(
                text,
                Some((
                    self.clone(),
                    kit::drag::Ghost::new(icons::DRAG, name.to_owned()),
                )),
            ),
            label,
        )
    }

    fn accepts(&self, other: &Self) -> bool {
        self.owner == other.owner && self.of != other.of
    }
}

/// The two roster kinds share keyboard moves and scroll behavior. A switch keeps the
/// pressed header in place, even when the previous form above it was several screens tall.
pub(super) fn row_block(
    root: &SplatRoot,
    block: Div,
    key: &str,
    order: RowOrder,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let state = &root.pages.encounters;
    let of = &order.of;
    let open = order.open;
    // Close the expanded form with a rule. Ordinary rows have their own padding.
    let block = if open {
        block.child(kit::rule())
    } else if let Some((target, words)) = &state.pending_row
        && target == of
    {
        block.child(kit::secondary_text(format!("{words} pending")))
    } else {
        block
    };
    let moved = state.focus_row.as_deref() == Some(key) || state.added_row.as_deref() == Some(key);
    let switching = open && state.switching && state.reveal.as_ref() == Some(of);
    let tops = state.row_tops.clone();
    let scroll = state.roster_scroll.clone();
    let key = key.to_owned();
    let mark = order.clone();
    let drop = order.clone();
    let block = kit::drag::target_with_feedback(
        block.id(ElementId::Name(format!("roster-drop:{key}").into())),
        move |drag: &RowOrder, _| {
            mark.accepts(drag).then_some(if drag.at < mark.at {
                kit::drag::Mark::After
            } else {
                kit::drag::Mark::Before
            })
        },
        cx.listener(move |root: &mut SplatRoot, drag: &RowOrder, _, cx| {
            if drop.accepts(drag) {
                drag.apply(root, RowMove::Onto(&drop));
                cx.notify();
            }
        }),
    );
    block
        .capture_key_down(
            cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
                let stroke = &event.keystroke;
                let mods = stroke.modifiers;
                if kit::menu::any_open(window, cx) {
                    return;
                }
                if open
                    && stroke.key == "escape"
                    && !mods.modified()
                    && !kit::field::clears_on_escape(window)
                    && root.pages.encounters.other_side.is_none()
                {
                    root.app.encounters.close_form();
                } else if let Some(up) = kit::key_list::move_up(event, cx) {
                    order.apply(root, if up { RowMove::Up } else { RowMove::Down });
                } else {
                    return;
                }
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .child(kit::on_prepaint(move |mut bounds, window, cx| {
            let previous = tops.borrow_mut().insert(key.clone(), bounds.top());
            if switching && let Some(top) = previous {
                bounds.origin.y -= top - scroll.bounds().top();
                kit::reveal::ask(bounds, kit::reveal::Align::Top, window, cx);
            } else if moved {
                kit::reveal::ask(bounds, kit::reveal::Align::Least, window, cx);
            }
        }))
        .into_any_element()
}

/// Keep room for three digits (up to 100) and the caret, even on an empty row.
pub(super) fn count_well(window: &Window) -> Pixels {
    kit::stepper::well_for(window, 3)
}

/// Both builders use the same keyboard controls up to the row's limit.
pub(super) fn count_stepper(
    id: ElementId,
    name: &str,
    (count, rejected): (u64, Option<&str>),
    maximum: u64,
    window: &Window,
    cx: &mut Context<SplatRoot>,
    change: impl Fn(&mut SplatRoot, &Result<i64, String>) + 'static,
) -> kit::stepper::Bound {
    kit::Stepper::new(
        id,
        format!("How many of {name}"),
        i64::try_from(count).unwrap_or(i64::MAX),
        1..=i64::try_from(maximum).unwrap_or(i64::MAX),
    )
    .well(count_well(window))
    .grouped()
    .review(rejected, kit::on_edit(cx, change))
}

pub(super) fn composition_heading(label: &str, count: usize, cost: Div) -> Div {
    kit::wrapping_row()
        .items_center()
        .justify_between()
        .gap_x(S)
        .min_h(theme::Density::Scan.control())
        .child(
            kit::h_flex()
                .gap(S)
                .child(kit::text(Type::Section, colors().text, label.to_owned()))
                .child(kit::text(
                    Type::Numeral,
                    colors().muted,
                    crate::design::grouped_number(count),
                )),
        )
        .child(cost)
}
