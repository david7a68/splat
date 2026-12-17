//! The group editor: the toolbar, title, save state, Default side, Belongs to, the members with their
//! counts, Changes and replacements, the notes, Add creatures, and the footer. Below 760 px the
//! members and Add creatures take turns under tabs. While its file changed on disk, the conflict
//! takes the editor's place. An encounter's own groups draw their fields here too (`fields`).
use super::changes;
use super::common::{editor_frame, narrow_panes, on_page, reason, row_menu, with_page};
use super::editor::{self, Layout, add_column_with, back_line, filter};
use crate::gui::theme::{Density, M, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use gpui::{AnyElement, Context, Div, ElementId, IntoElement, ParentElement, Styled, Window, div};
use splat_encounters_ui::encounters::model::{
    ANY_ENCOUNTER, BelongsDetail, BelongsMatches, BelongsRevision, ChangesOf, GroupAt, GroupFields,
    GroupView, HeadAct, MemberAct, MemberRow, MemberTarget, Roster, SaveTarget,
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
    let history = kit::messages::Footer::new("group-editor-footer", window, cx);
    let lines = root
        .app
        .encounters
        .group_footer(&history.frame, &active.path);
    let choices = kit::menu::is_open(&super::filter::menu_id(), window, cx)
        .then(|| root.app.encounters.filter_choices(Roster::Group));
    let focus_name = root.app.encounters.take_focus_name();
    let focus_search = root.app.encounters.take_focus_search();
    let (content, add_width) = editor::widths(root, window, cx);
    let layout = Layout::new(content, add_width, window);
    let narrow = matches!(layout, Layout::Tabs(_));
    root.pages.encounters.saves = Some(super::SaveForms::Group);
    let head = head(root, &view, layout, focus_name, cx);
    let repairs = {
        let ctx = root.ctx.clone();
        root.app.encounters.duplicate_repairs(&ctx)
    };
    let body: AnyElement = match add {
        Some(add) if !view.reading => {
            super::common::scroll_owner(root, true, view.id.as_u128(), narrow);
            let members = kit::Pane::new(("group-members", view.id.as_u128() as u64))
                .flush()
                .scroll(&root.pages.encounters.roster_scroll.clone())
                .child(fields(
                    root,
                    GroupAt::Open,
                    &view.fields,
                    layout.writing(),
                    window,
                    cx,
                ));
            let members = editor::roster_drop("group-members-drop", Roster::Group, members, cx);
            super::common::reveal_drawn(root);
            let room = if narrow { content } else { add_width - M };
            let columns = editor::results_columns(root, &add, room, window);
            let side = add_column_with(
                &add,
                (&[], &repairs),
                choices.as_ref(),
                (
                    focus_search,
                    !narrow,
                    narrow.then_some(view.summary.as_str()),
                ),
                (root, columns),
                window,
                cx,
            );
            if narrow {
                narrow_panes(
                    root,
                    ("group-narrow-tabs", "Members", "Add creatures"),
                    view.fields.count,
                    (members, side.into_any_element()),
                    None,
                    cx,
                )
            } else {
                editor::panes(members, editor::search_pane(side).flex_none().w(add_width))
            }
        }
        _ => editor::reading(),
    };
    editor_frame(
        ("group-editor", history),
        root,
        head,
        body,
        (lines, None),
        add_width,
        cx,
    )
}

fn head(
    root: &SplatRoot,
    view: &GroupView,
    layout: Layout,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let back = back_line(
        "group-back",
        view.back.word,
        view.back.name,
        view.back.held,
        on_page(cx, |page, ctx, active, campaigns| {
            page.group_head_act(ctx, active, campaigns.modules(), HeadAct::Back);
        }),
    );
    let save = super::common::save_button(root, SaveTarget::Group, view.save_primary)
        .blocked(view.save_blocked.clone())
        .on_click(on_page(cx, |page, ctx, active, campaigns| {
            page.group_head_act(ctx, active, campaigns.modules(), HeadAct::Save);
        }));
    let name = kit::TextField::new(
        ElementId::Name(format!("group-name:{}", view.id).into()),
        view.name.clone(),
    )
    .name("Group name")
    .placeholder("Group name")
    .text_type(Type::Title)
    .focus_selected(focus)
    .on_change(kit::on_edit(cx, |root, words: &str| {
        root.app.encounters.edit_group(|group| group.name(words));
    }))
    .on_enter(kit::on_act(cx, |root| {
        super::filter::reset(root);
        root.app.encounters.ask_focus_search();
    }));

    let mut row = super::common::editor_state(root, &view.state, cx);
    if view.discard {
        row = row.child(
            kit::Button::quiet("group-discard", "Discard")
                .density(Density::Read)
                .on_click(on_page(cx, |page, ctx, active, campaigns| {
                    page.group_head_act(ctx, active, campaigns.modules(), HeadAct::Discard);
                })),
        );
    }
    for words in [view.elsewhere, view.empty_reason].into_iter().flatten() {
        row = row.child(reason(words).whitespace_nowrap().ml(S));
    }
    layout.header(back, name, row, save)
}

/// Default side, Belongs to, the members and the notes (`group_fields`), for the group editor
/// and for each of an encounter's own groups.
pub(super) fn fields(
    root: &mut SplatRoot,
    at: GroupAt,
    view: &GroupFields,
    writing: Option<editor::Writing>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let key = format!("{at:?}:{}", view.id);
    let label = changes::label;
    let side = kit::h_flex()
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
    let belongs = kit::h_flex().gap(S).child(label("Belongs to")).child(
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
                    root.app.encounters.group_belongs_to(at, encounter);
                    cx.notify();
                    kit::Answer::Took
                }),
        ),
    );
    let owned = matches!(at, GroupAt::Owned(_));
    let show_belongs = !owned || kit::menu::is_open(&belongs_picker(at, view.id), window, cx);
    let heading = if owned {
        kit::h_flex()
            .gap(S)
            .child(kit::text::group_label("Members", view.count))
            .child(reason(view.heading.clone()))
    } else {
        super::common::composition_heading(
            "Members",
            view.count,
            kit::text(Type::NumeralLarge, colors().text, view.heading.clone()),
        )
    };
    let mut column = kit::v_flex()
        .gap(XS)
        .w_full()
        .child(side)
        .children(super::common::hostility(
            root,
            format!("group-side:{key}"),
            Some(at),
            &view.side,
            cx,
        ))
        .children(show_belongs.then_some(belongs))
        .children(view.belongs_help.filter(|_| show_belongs).map(kit::help))
        .children(
            view.belongs_fault
                .map(|words| kit::Message::new(kit::Tone::Warning, words).small()),
        )
        .children((!owned).then(|| kit::gap(S)))
        .child(heading)
        .child(kit::rule());
    if view.members.is_empty() && view.unread.is_empty() {
        column = column.child(super::common::empty_roster(false));
    }
    column = column.children(super::unread_rows(
        &key,
        &view.unread,
        view.unread_source.as_ref(),
    ));
    for member in &view.members {
        column = column.child(member_row(root, at, view.notes.owner, member, window, cx));
    }
    let notes = super::common::notes(
        root,
        &view.notes,
        "Group notes",
        "When they arrive, what they want. Markdown is fine.",
        window,
        cx,
    )
    .rows(4);
    let notes = editor::notes_field(
        Some("Group notes"),
        notes,
        writing,
        &view.notes.snapshot.words,
    );
    match writing {
        Some(writing) => writing.columns(notes, kit::target(column, "Roster column")),
        None if matches!(at, GroupAt::Owned(_)) => column.child(
            kit::QuietSection::new(
                ElementId::Name(format!("owned-notes:{}", view.id).into()),
                if view.notes.snapshot.words.is_empty() {
                    "Add notes"
                } else {
                    "Notes"
                },
            )
            .default_open(!view.notes.snapshot.words.is_empty())
            .child(notes),
        ),
        None => column.child(notes),
    }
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
    target: MemberTarget,
    act: MemberAct<'static>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |root: &mut SplatRoot, _, _, cx| {
        root.app.encounters.member_act(target, act);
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
    root: &mut SplatRoot,
    at: GroupAt,
    owner: Uuid,
    member: &MemberRow,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let index = member.index;
    let target = member.target;
    let count = member.count;
    let this = ChangesOf::Member(target);
    let order = super::common::RowOrder::new(owner, index, this.clone(), member.open);
    let detail = super::common::facts_line(&member.parts, None, member.change_word.is_some());
    let facts = order.description(
        &member.name,
        detail,
        member.change_word.as_deref(),
        member_id(at, "member-change", index),
        cx,
    );
    let stepper = super::common::count_stepper(
        member_id(at, "member-count", index),
        &member.name,
        (count, member.rejected_count.as_deref()),
        splat_content::content::encounter_group::MAX_COUNT,
        window,
        cx,
        move |root, number| {
            root.app
                .encounters
                .member_act(target, MemberAct::Count(number))
        },
    );
    let mut items = order.menu(
        Some(member.edit_word),
        member.creature,
        member.first,
        member.last,
        cx,
    );
    items.extend([
        kit::MenuItem::new("Duplicate")
            .blocked(member.fault.as_ref().map(|_| "Repair this member first."))
            .on_click(act(cx, target, MemberAct::Duplicate)),
        kit::MenuItem::new("Remove")
            .rule_before()
            .removal()
            .on_click(act(cx, target, MemberAct::Remove)),
    ]);
    let edit = order.edit_button(
        root,
        member_id(at, "member-edit", index),
        &member.key,
        (member.edit_word, member.edit_name.clone()),
        window,
        cx,
    );
    let mut block = kit::v_flex().gap(XS).py(XS).child(
        kit::h_flex()
            .gap(S)
            .child(stepper)
            .child(facts)
            .child(edit)
            .child(row_menu(
                member_id(at, "member-menu", index),
                &member.name,
                items,
            )),
    );
    if let Some(problem) = &member.fault {
        // The fault, its help under its words, then its repair at them.
        let message = kit::Message::new(
            if problem.error {
                kit::Tone::Error
            } else {
                kit::Tone::Warning
            },
            problem.words.clone(),
        )
        .small();
        block = block.child(if problem.check_packages {
            message
                .detail(kit::help(
                    "Choose a replacement, check the packages it uses, or remove this member.",
                ))
                .action(
                    kit::Button::secondary(
                        member_id(at, "member-packages", index),
                        "Open Campaign packages",
                    )
                    .density(Density::Read)
                    .on_click(kit::clicked(cx, |root| {
                        root.ctx.set(crate::requests::OPEN_CAMPAIGN_PACKAGES, true);
                    })),
                )
        } else {
            message.detail(kit::help("Choose a replacement or remove this member."))
        });
        if member.open {
            let key = member.key.clone();
            let gone = key.clone();
            let picker = changes::replacement(
                root,
                &key,
                1,
                "",
                move |root: &mut SplatRoot, creature, _| {
                    root.app.encounters.replace_member(target, creature);
                    root.pages.encounters.replacing.remove(&gone);
                },
                cx,
            );
            block = block.child(super::common::revealed_form(
                root,
                &ChangesOf::Member(target),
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
        && let Some(form) = root.app.encounters.changes_form(&ChangesOf::Member(target))
    {
        let form = changes::form(root, ChangesOf::Member(target), form, None, cx);
        block = block.child(form);
    }
    let block = super::common::row_block(root, block, &member.key, order, cx);
    if member.open && member.fault.is_none() {
        super::common::revealed_form(root, &this, block)
    } else {
        block
    }
}
