//! The group editor: the back
//! line, the name with Save group, the save row, Default side, Belongs to, the members with their
//! counts, Changes and replacements, the notes, Add creatures, and the footer. Below 760 px the
//! members and Add creatures take turns under tabs. While its file changed on disk, the conflict
//! takes the editor's place. An encounter's own groups draw their fields here too (`fields`).
use super::changes;
use super::common::{footer, on_page, reason, row_menu, with_page};
use super::editor::{NARROW, add_column_with, back_line, filter};
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, LIST_MEASURE, M, PANEL_MIN_WIDTH, S, Type, XS, colors,
};
use crate::gui::{SplatRoot, icons, kit};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, Div, ElementId, IntoElement, ParentElement, Styled, Window, div, px,
};
use splat_encounters_ui::encounters::model::{
    ANY_ENCOUNTER, BelongsDetail, BelongsMatches, BelongsRevision, ChangesOf, GroupAt, GroupFields,
    GroupView, HeadAct, MemberAct, MemberRow, NarrowPane, Roster,
};
use uuid::Uuid;

/// The group editor.
pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(active) = root.app.campaigns.active_campaign() else {
        return div().into_any_element();
    };
    if let Some(disk) = root.app.encounters.group_disk() {
        return super::disk::view(
            "group-disk",
            &disk,
            |root: &mut SplatRoot, keep| {
                with_page(root, |page, ctx, active, campaigns| {
                    page.group_disk_choice(ctx, active, campaigns.modules(), keep)
                });
            },
            cx,
        );
    }
    let ctx = root.ctx.clone();
    let sources = splat_encounters_ui::loot_editor::sources(&ctx);
    let Some(view) = root.app.encounters.group_frame(sources.as_deref()) else {
        return div().into_any_element();
    };
    let add = root.app.encounters.add_view(Roster::Group, filter(&ctx));
    let lines = root.app.encounters.group_footer(&active.path);
    let choices = kit::menu::is_open(&super::filter::menu_id(), window, cx)
        .then(|| root.app.encounters.filter_choices(Roster::Group));
    let focus_name = root.app.encounters.take_focus_name();
    let focus_search = root.app.encounters.take_focus_search();
    // The room the editor is laid out in (beside Lookup, in the session plan), never more than
    // the window gives the page: content wider than the room must not widen it.
    let page = root.page_width(window, cx);
    let content = root
        .pages
        .encounters
        .room
        .get()
        .map_or(page, |room| room.min(page));
    let narrow = content < NARROW;
    // The Add creatures column keeps its own width here: the group editor does not drag it.
    let add_width = super::editor::natural_add_width(content, window);
    let members_width = (content - add_width).clamp(PANEL_MIN_WIDTH, LIST_MEASURE);
    let head = head(
        &view,
        if narrow { content } else { members_width },
        focus_name,
        cx,
    );
    let repairs = {
        let ctx = root.ctx.clone();
        root.app.encounters.duplicate_repairs(&ctx)
    };
    let body: AnyElement =
        match add {
            Some(add) if !view.reading => {
                super::common::scroll_owner(root, true, view.id.as_u128());
                let members = kit::Pane::new(("group-members", view.id.as_u128() as u64))
                    .flush()
                    .scroll(&root.pages.encounters.roster_scroll.clone())
                    .child(kit::scroll_column(
                        ("group-members-scroll", view.id.as_u128() as u64),
                        fields(root, GroupAt::Open, &view.fields, cx).max_w(LIST_MEASURE),
                    ));
                let members =
                    super::editor::roster_drop("group-members-drop", Roster::Group, members, cx);
                super::common::reveal_drawn(root);
                let room = if narrow { content } else { add_width - M };
                let columns = super::editor::results_columns(root, &add, room, window);
                if narrow {
                    let summary = view.summary.clone();
                    let side = add_column_with(
                        &add,
                        (&[], &repairs),
                        choices.as_ref(),
                        (focus_search, false, Some(&summary)),
                        (root, columns),
                        window,
                        cx,
                    );
                    narrow_body(root, &view, members, side.into_any_element(), cx)
                } else {
                    div()
                        .flex()
                        .flex_row()
                        .size_full()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .max_w(LIST_MEASURE)
                                .pr(S)
                                .child(members),
                        )
                        .child(div().flex_none().w(add_width).h_full().pl(M).child(
                            add_column_with(
                                &add,
                                (&[], &repairs),
                                choices.as_ref(),
                                (focus_search, true, None),
                                (root, columns),
                                window,
                                cx,
                            ),
                        ))
                        .into_any_element()
                }
            }
            _ => super::editor::reading(),
        };
    // The editor's head, both panes and its footer share one scope: its results are the
    // whole editor's.
    let scope = kit::UndoScope::new("group-editor");
    let footer_lines = footer("group-editor-footer", &scope, lines, cx);
    scope
        .surface(div())
        .flex()
        .flex_col()
        .size_full()
        .min_w_0()
        .overflow_hidden()
        .child(super::common::room_probe(
            root.pages.encounters.room.clone(),
        ))
        .child(head)
        .child(kit::rule())
        .child(div().flex_1().min_h_0().pt(S).child(body))
        .when(!footer_lines.is_empty(), |editor| {
            editor.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(S)
                    .pt(S)
                    .border_t(HAIRLINE_WIDTH)
                    .border_color(colors().hairline)
                    .children(footer_lines),
            )
        })
        .into_any_element()
}

/// The narrow group editor: `Members N` and `Add creatures` as tabs, the chosen pane under them.
fn narrow_body(
    root: &SplatRoot,
    view: &GroupView,
    members: AnyElement,
    side: AnyElement,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let pane = root.app.encounters.narrow_pane();
    let count = if view.fields.count == 0 {
        "Members".to_owned()
    } else {
        format!(
            "Members {}",
            crate::design::count(view.fields.count, "", "")
        )
    };
    let tabs = kit::Segmented::new(
        "group-narrow-tabs",
        [count, "Add creatures".to_owned()],
        usize::from(pane == NarrowPane::Add),
    )
    .on_select(cx.listener(|root: &mut SplatRoot, at: &usize, _, cx| {
        root.app.encounters.show_narrow_pane(if *at == 0 {
            NarrowPane::Roster
        } else {
            NarrowPane::Add
        });
        cx.notify();
    }));
    kit::tabs::scope(div(), "group-narrow-tabs")
        .flex()
        .flex_col()
        .size_full()
        .gap(S)
        .child(div().flex().child(tabs))
        .child(div().flex_1().min_h_0().child(match pane {
            NarrowPane::Roster => members,
            NarrowPane::Add => side,
        }))
        .into_any_element()
}

fn head(view: &GroupView, column: gpui::Pixels, focus: bool, cx: &mut Context<SplatRoot>) -> Div {
    let back = back_line(
        "group-back",
        view.back.word,
        view.back.name,
        view.back.held,
        on_page(cx, |page, ctx, active, campaigns| {
            page.group_head_act(ctx, active, campaigns.modules(), HeadAct::Back);
        }),
    );
    let save = if view.save_primary {
        kit::Button::primary("group-save", "Save group")
    } else {
        kit::Button::secondary("group-save", "Save group")
    }
    .blocked(view.save_blocked.clone())
    .key("Ctrl+S")
    .on_click(on_page(cx, |page, ctx, active, campaigns| {
        page.group_head_act(ctx, active, campaigns.modules(), HeadAct::Save);
    }));
    let name = super::editor::head_name(column).child(
        kit::TextField::new(
            ElementId::Name(format!("group-name:{}", view.id).into()),
            view.name.clone(),
        )
        .name("Group name")
        .placeholder("Group name")
        .text_type(Type::Heading)
        .focus_selected(focus)
        .on_change(cx.listener(|root: &mut SplatRoot, words: &str, _, cx| {
            root.app.encounters.edit_group(|group| group.name(words));
            cx.notify();
        })),
    );
    let name_row = super::editor::head_row(name, save);
    let (icon, word, color) = &view.state;
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .min_h(Density::Read.control())
        .child(kit::status(&kit::Status::new(
            icon.clone(),
            word.clone(),
            crate::gui::theme::color(*color),
        )));
    if view.discard {
        row = row.child(
            kit::Button::quiet("group-discard", "Discard")
                .density(Density::Read)
                .on_click(on_page(cx, |page, ctx, active, campaigns| {
                    page.group_head_act(ctx, active, campaigns.modules(), HeadAct::Discard);
                })),
        );
    }
    for words in [view.elsewhere.or(view.lock_reason), view.empty_reason]
        .into_iter()
        .flatten()
    {
        row = row.child(reason(words).whitespace_nowrap().ml(S));
    }
    div()
        .flex()
        .flex_col()
        .gap(XS)
        .pb(S)
        .child(back)
        .child(name_row)
        .child(row)
}

/// Default side, Belongs to, the members and the notes (`group_fields`), for the group editor
/// and for each of an encounter's own groups.
pub(super) fn fields(
    root: &SplatRoot,
    at: GroupAt,
    view: &GroupFields,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let c = colors();
    let key = format!("{at:?}:{}", view.id);
    let label = |words: &'static str| div().w(px(80.0)).flex_none().child(reason(words));
    let side = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .child(label("Default side"))
        .child(super::common::side_choice(
            root,
            (format!("group-side:{key}"), "Default side"),
            &view.side,
            &[],
            move |root: &mut SplatRoot, side: &str| {
                root.app
                    .encounters
                    .edit_group_at(at, |group| group.side(side));
            },
            cx,
        ));
    let belongs = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .child(label("Belongs to"))
        .child(
            div().flex_1().child(
                kit::Picker::new(belongs_picker(at, view.id), "Belongs to", Belongs(at), cx)
                    .chosen(view.belongs_words.clone(), view.belongs)
                    .search_name("Find an encounter")
                    .clear(ANY_ENCOUNTER)
                    .density(Density::Read)
                    .on_pick(move |root: &mut SplatRoot, pick, _, cx| {
                        let encounter = match pick {
                            kit::Pick::Row(id) => Some(id),
                            kit::Pick::Clear | kit::Pick::Create(_) => None,
                        };
                        root.app
                            .encounters
                            .edit_group_at(at, |group| group.belongs(encounter));
                        cx.notify();
                        kit::Answer::Took
                    }),
            ),
        );
    let mut heading = kit::label("Members", view.count);
    if !view.heading.is_empty() {
        heading = heading.child(kit::text(
            Type::Small,
            c.muted,
            format!("· {}", view.heading),
        ));
    }
    let mut column = div()
        .flex()
        .flex_col()
        .gap(XS)
        .w_full()
        .child(side)
        .child(kit::help(
            "Party, enemies, or any other name, such as rivals.",
        ))
        .child(kit::gap(S))
        .child(belongs)
        .children(view.belongs_help.map(kit::help))
        .children(
            view.belongs_fault
                .map(|words| kit::Message::new(kit::Tone::Warning, words).small()),
        )
        .child(kit::gap(S))
        .child(heading);
    if view.members.is_empty() && view.unread.is_empty() {
        column = column.child(reason("No members yet. Add creatures from the search."));
    }
    for words in &view.unread {
        column = column.child(kit::Message::new(kit::Tone::Warning, words.clone()).small());
    }
    for member in &view.members {
        column = column.child(member_row(root, at, member, cx));
    }
    column.child(kit::gap(M)).child(kit::field(
        "Group notes",
        None,
        None,
        kit::TextEditor::new(
            ElementId::Name(format!("group-notes:{key}").into()),
            view.notes.clone(),
        )
        .name("Group notes")
        .placeholder("When they arrive, what they want. Markdown is fine.")
        .rows(4)
        .on_change(
            cx.listener(move |root: &mut SplatRoot, words: &str, _, cx| {
                root.app
                    .encounters
                    .edit_group_at(at, |group| group.notes(words));
                cx.notify();
            }),
        ),
    ))
}

/// The element of Belongs to's picker for the group at `at` (its id `group`): the encounter's
/// `Move to another encounter…` opens it.
pub(super) fn belongs_picker(at: GroupAt, group: Uuid) -> ElementId {
    ElementId::Name(format!("group-belongs:{at:?}:{group}").into())
}

/// Belongs to's encounters, as the picker asks for them: the campaign's name index, read once
/// for each change of the words or of the encounters (`Encounters::belongs_find`), and only the
/// rows in view.
struct Belongs(GroupAt);

impl kit::PickerSource<SplatRoot> for Belongs {
    type Key = Uuid;
    type Matches = BelongsMatches;
    type Revision = BelongsRevision;

    fn revision(&self, root: &SplatRoot) -> BelongsRevision {
        root.app.encounters.belongs_revision(self.0)
    }

    fn find(&self, root: &SplatRoot, words: &str) -> BelongsMatches {
        root.app.encounters.belongs_find(self.0, words)
    }

    fn count(&self, matches: &BelongsMatches) -> usize {
        matches.len()
    }

    fn rows(
        &self,
        root: &SplatRoot,
        matches: &BelongsMatches,
        range: std::ops::Range<usize>,
    ) -> Vec<kit::PickerRow<Uuid>> {
        root.app
            .encounters
            .belongs_rows(self.0, matches, range)
            .into_iter()
            .map(|row| kit::PickerRow {
                key: row.id,
                words: row.name.into(),
                detail: row.detail.map(|detail| match detail {
                    BelongsDetail::File(path) => kit::picker::Detail::Path(path.into()),
                    BelongsDetail::Unsaved => kit::picker::Detail::Words("Not saved yet".into()),
                }),
            })
            .collect()
    }

    fn position(&self, root: &SplatRoot, matches: &BelongsMatches, id: &Uuid) -> Option<usize> {
        root.app.encounters.belongs_position(self.0, matches, *id)
    }
}

fn act(
    cx: &mut Context<SplatRoot>,
    at: GroupAt,
    act: MemberAct,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |root: &mut SplatRoot, _, _, cx| {
        root.app.encounters.member_act_at(at, act);
        cx.notify();
    })
}

/// The member's element ids: the open group's keep plain names (`member-more-0`), an
/// encounter's own group's add its place.
fn member_id(at: GroupAt, words: &str, index: usize) -> ElementId {
    match at {
        GroupAt::Open => ElementId::Name(format!("{words}-{index}").into()),
        GroupAt::Owned(group) => ElementId::Name(format!("{words}-{group}-{index}").into()),
    }
}

/// One member: its name and stats with its change words, its fault, its count with − and +,
/// Edit (or `Replace…`) and its menu; while open its Changes, or the replacement picker.
fn member_row(
    root: &SplatRoot,
    at: GroupAt,
    member: &MemberRow,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let c = colors();
    let index = member.index;
    let count = member.count;
    let mut detail = div().flex().flex_row().flex_wrap().items_baseline().gap(XS);
    if !member.detail.is_empty() {
        detail = detail.child(kit::text(Type::Small, c.muted, member.detail.clone()));
    }
    if member.hp_missing && !member.detail.contains("HP not set") {
        detail = detail.child(kit::status(&kit::Status::new(
            icons::WARN,
            "HP not set",
            c.result.warning,
        )));
    }
    if let Some(word) = &member.change_word {
        if !member.detail.is_empty() {
            detail = detail.child(kit::text(Type::Small, c.muted, "·"));
        }
        detail = detail
            .child(kit::icon(icons::CHANGED, Type::Small, c.muted))
            .child(
                kit::Link::new(member_id(at, "member-change", index), word.clone())
                    .small()
                    .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
                        super::common::toggle_member(root, at, index);
                        cx.notify();
                    })),
            );
    }
    let stepper = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(XS)
        .child(reason("Count"))
        .child(
            // The shared stepper for a count, with − and + and typing, up to `MAX_COUNT`
            //.
            kit::Stepper::new(
                member_id(at, "member-count", index),
                format!("How many of {}", member.name),
                i64::try_from(count).unwrap_or(i64::MAX),
                1..=i64::try_from(splat_content::content::encounter_group::MAX_COUNT)
                    .unwrap_or(i64::MAX),
            )
            .grouped()
            .on_change(cx.listener(
                move |root: &mut SplatRoot, number: &i64, _, cx| {
                    let number = u64::try_from(*number).unwrap_or(1);
                    root.app
                        .encounters
                        .member_act_at(at, MemberAct::Count(index, number));
                    cx.notify();
                },
            )),
        );
    let items = vec![
        kit::MenuItem::new("Move up")
            .icon(icons::MOVE_UP)
            .blocked(member.first.then_some("Already first."))
            .on_click(act(cx, at, MemberAct::Up(index))),
        kit::MenuItem::new("Move down")
            .icon(icons::MOVE_DOWN)
            .blocked(member.last.then_some("Already last."))
            .on_click(act(cx, at, MemberAct::Down(index))),
        kit::MenuItem::new("Remove")
            .icon(icons::REMOVE)
            .on_click(act(cx, at, MemberAct::Remove(index))),
    ];
    let edit = kit::Button::quiet(member_id(at, "member-edit", index), member.edit_word)
        .name(member.edit_name.clone())
        .density(Density::Read)
        .selected(member.open)
        .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
            super::common::toggle_member(root, at, index);
            cx.notify();
        }));
    let mut block = div()
        .flex()
        .flex_col()
        .gap(XS)
        .py(XS)
        .child(kit::text::one_line(
            Type::Strong,
            c.text,
            format!("{}. {}", member.number, member.name),
        ))
        .child(detail)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(S)
                .child(stepper)
                .child(div().flex_1())
                .child(edit)
                .child(row_menu(
                    member_id(at, "member-menu", index),
                    &member.name,
                    items,
                )),
        );
    if let Some((words, error)) = &member.fault {
        // The fault, its help under its words, then its repair at them.
        block = block.child(
            kit::Message::new(
                if *error {
                    kit::Tone::Error
                } else {
                    kit::Tone::Warning
                },
                words.clone(),
            )
            .small()
            .detail(kit::help(
                "Choose a replacement, check the packages it uses, or remove this member.",
            ))
            .action(
                kit::Button::secondary(
                    member_id(at, "member-packages", index),
                    "Campaign → Packages",
                )
                .density(Density::Read)
                .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
                    root.ctx.set(crate::requests::OPEN_CAMPAIGN_PACKAGES, true);
                    cx.notify();
                })),
            ),
        );
        if member.open {
            let key = member.key.clone();
            let gone = key.clone();
            let picker = changes::replacement(
                root,
                &key,
                1,
                "",
                move |root: &mut SplatRoot, creature, _| {
                    root.app.encounters.replace_member(at, index, creature);
                    root.pages.encounters.replacing.remove(&gone);
                },
                cx,
            );
            block = block.child(super::common::revealed_form(
                root,
                &ChangesOf::Member(at, index),
                picker,
            ));
        }
    }
    if let Some(words) = &member.change_fault {
        block = block
            .child(kit::Message::new(kit::Tone::Error, words.clone()).small())
            .child(changes::change_rows(&member.change_rows));
    }
    if member.open
        && let Some(form) = root
            .app
            .encounters
            .changes_form(&ChangesOf::Member(at, index))
    {
        let form = changes::form(root, ChangesOf::Member(at, index), form, cx);
        block = block.child(super::common::revealed_form(
            root,
            &ChangesOf::Member(at, index),
            form,
        ));
    }
    block.child(kit::rule())
}
