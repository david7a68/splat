//! A creature's Changes, for a roster row and a group's member:
//! its heading, the display name, each number with how it changes and its preview, the
//! side, the starting conditions, the note and the creature's own loot. Every edit goes to
//! `Encounters::edit_changes`, which keeps the block one the form can read.
use super::loot::{self, LootOwner};
use crate::gui::theme::{Density, FORM_WIDTH, L, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{Context, Div, ElementId, ParentElement, Pixels, Styled, div, px};
use splat_encounters_ui::encounters::model::{
    ChangeEdit, ChangeHow, ChangeRowView, ChangesForm, ChangesOf, SideView, change_loot_key,
};

/// A label's width before its field (`LABEL_WIDTH`).
const LABEL_WIDTH: Pixels = px(120.0);

/// A number's well: a signed amount of a few digits.
const NUMBER_WELL: Pixels = px(56.0);

pub(super) fn label(words: &'static str) -> Div {
    div()
        .w(LABEL_WIDTH)
        .flex_none()
        .child(kit::secondary_text(words))
}

/// A handler that sends one edit of this form.
fn edit(
    cx: &mut Context<SplatRoot>,
    of: &ChangesOf,
    make: impl Fn() -> ChangeEdit + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    let of = of.clone();
    cx.listener(move |root: &mut SplatRoot, _, _, cx| {
        root.app.encounters.edit_changes(&of, make());
        cx.notify();
    })
}

/// Escape in one of the form's text fields: the form closes, as Done does.
fn close_on_escape(
    cx: &mut Context<SplatRoot>,
) -> impl Fn(&mut gpui::Window, &mut gpui::App) + 'static {
    super::editor::on_key(cx, |root| root.app.encounters.close_form())
}

/// The form, under its row.
pub(super) fn form(
    root: &SplatRoot,
    of: ChangesOf,
    form: ChangesForm,
    mut starting: Option<Div>,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let key = form.key.clone();
    // The press that opened the form asked for its reveal (`toggle_row`): in that one frame the
    // display name takes the keyboard, so the DM types at once.
    let opening =
        !root.pages.encounters.switching && root.pages.encounters.reveal.as_ref() == Some(&of);
    let heading = kit::h_flex().min_h(Density::Read.control()).child(
        div()
            .flex_1()
            .child(kit::text::group_label(form.title.clone(), 0)),
    );
    let mut column = kit::v_flex().gap(XS).pt(XS).pb(S).child(heading);
    if let Some(words) = form.unreadable {
        return column.child(kit::Message::new(kit::Tone::Error, words).small());
    }
    if let Some(words) = form.top_fault.clone() {
        column = column.child(kit::Message::new(kit::Tone::Error, words).small());
    }
    match &form.side {
        SideView::Hidden => {}
        SideView::Row { side, sides } => {
            column = column.child(
                kit::h_flex()
                    .flex_wrap()
                    .gap(S)
                    .child(label("Side"))
                    .child(super::common::side_choice(
                        root,
                        (format!("changes-side:{key}"), "Changed side"),
                        side,
                        sides,
                        {
                            let of = of.clone();
                            move |root: &mut SplatRoot, side: &str| {
                                root.app
                                    .encounters
                                    .edit_changes(&of, ChangeEdit::Side(Some(side.to_owned())));
                            }
                        },
                        cx,
                    ))
                    .child(
                        kit::Button::quiet(
                            ElementId::Name(format!("changes-same-row:{key}").into()),
                            "Same as row",
                        )
                        .density(Density::Read)
                        .on_click(edit(cx, &of, || ChangeEdit::Side(None))),
                    ),
            );
        }
        SideView::Group { side, changed } => {
            let mut row = kit::h_flex().flex_wrap().gap(S).child(label("Side")).child(
                super::common::side_choice(
                    root,
                    (format!("changes-side:{key}"), "Changed side"),
                    side,
                    &[],
                    {
                        let of = of.clone();
                        move |root: &mut SplatRoot, side: &str| {
                            root.app
                                .encounters
                                .edit_changes(&of, ChangeEdit::Side(Some(side.to_owned())));
                        }
                    },
                    cx,
                ),
            );
            if *changed {
                row = row.child(
                    kit::Button::quiet(
                        ElementId::Name(format!("changes-same-group:{key}").into()),
                        "Same as group",
                    )
                    .density(Density::Read)
                    .on_click(edit(cx, &of, || ChangeEdit::Side(None))),
                );
            }
            column = column.child(row);
        }
    }
    let custom = match (&of, &form.side) {
        (ChangesOf::Row(_), SideView::Row { side, .. }) => Some((None, side)),
        (
            ChangesOf::Member(target),
            SideView::Group {
                side,
                changed: true,
            },
        ) => Some((Some(target.group()), side)),
        _ => None,
    };
    if let Some((group, side)) = custom {
        column = column.children(super::common::hostility(
            root,
            format!("changes-side:{key}"),
            group,
            side,
            cx,
        ));
    }
    column = column.child(text_row(
        &of,
        (
            &key,
            "Display name",
            form.name.clone(),
            form.name_hint.clone(),
        ),
        ChangeEdit::Name,
        opening,
        cx,
    ));
    if let Some(fault) = form.name_fault {
        column = column.child(
            div()
                .pl(LABEL_WIDTH + S)
                .child(kit::Message::new(kit::Tone::Error, fault).small()),
        );
    }
    for row in &form.rows {
        column = column.child(change_row(&of, &key, row, cx));
        if row.label == "Maximum HP" {
            column = column.children(starting.take());
        }
    }
    column = column.children(starting);
    if let Some(conditions) = &form.conditions {
        column = column
            .child(kit::gap(S))
            .child(kit::text::group_label("Starting conditions", 0))
            .child(conditions_block(root, &of, &key, conditions, cx));
    }
    column = column.child(text_row(
        &of,
        (
            &key,
            "Note",
            form.note.clone(),
            "Why this creature differs".to_owned(),
        ),
        ChangeEdit::Note,
        false,
        cx,
    ));
    column = column.child(kit::gap(S)).child(
        div().max_w(FORM_WIDTH + px(160.0)).child(
            loot::list(
                root,
                change_loot_key(&key),
                form.loot_name.clone(),
                form.loot.clone().into_iter().collect(),
                LootOwner::Changes(of),
                false,
                cx,
            )
            .rows,
        ),
    );
    column
}

/// A text row: its label, then its field (`text_row`), which takes the keyboard in the frame
/// `focus` is given. Escape in it closes the form, as Done does.
fn text_row(
    of: &ChangesOf,
    (key, label_words, value, hint): (&str, &'static str, String, String),
    make: fn(String) -> ChangeEdit,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let of = of.clone();
    kit::h_flex().gap(S).child(label(label_words)).child(
        div().w(px(320.0)).min_w(px(120.0)).child(
            kit::TextField::new(
                ElementId::Name(format!("changes-{label_words}:{key}").into()),
                value,
            )
            .name(label_words)
            .placeholder(hint)
            .focus_selected(focus)
            .on_escape(close_on_escape(cx))
            .on_change(
                cx.listener(move |root: &mut SplatRoot, words: &str, _, cx| {
                    root.app
                        .encounters
                        .edit_changes(&of, make(words.to_owned()));
                    cx.notify();
                }),
            ),
        ),
    )
}

/// One number: its label, how it changes, its value or amount, its preview, and its fault
/// under its own field (`change_row`).
fn change_row(of: &ChangesOf, key: &str, row: &ChangeRowView, cx: &mut Context<SplatRoot>) -> Div {
    let c = colors();
    let label_words = row.label;
    let mut hows = vec![(ChangeHow::Same, "Same")];
    if row.can_set {
        hows.push((ChangeHow::Set, "Set to"));
    }
    hows.push((ChangeHow::Add, "Add"));
    let how_of = of.clone();
    let effective = row.effective;
    let mut line = kit::wrapping_row().gap(S).child(label(label_words)).child(
        kit::Dropdown::keyed(
            ElementId::Name(format!("changes-how:{label_words}:{key}").into()),
            format!("{label_words}: how it changes"),
            hows,
            Some(row.how),
        )
        .width(px(86.0))
        .density(Density::Read)
        .on_select(kit::on_edit(cx, move |root, how: &ChangeHow| {
            root.app
                .encounters
                .edit_changes(&how_of, ChangeEdit::How(label_words, *how, effective));
        })),
    );
    if row.how == ChangeHow::Set && (row.inherited.is_none() || row.pending.is_some()) {
        let number_of = of.clone();
        line = line.child(
            kit::TextField::new(
                ElementId::Name(format!("changes-set:{label_words}:{key}").into()),
                row.pending
                    .clone()
                    .unwrap_or_else(|| row.number.to_string()),
            )
            .width(NUMBER_WELL)
            .name(format!("{label_words}: value"))
            .on_escape(close_on_escape(cx))
            .on_change(kit::on_edit(cx, move |root, words: &str| {
                root.app.encounters.edit_changes(
                    &number_of,
                    ChangeEdit::SetText(label_words, words.to_owned()),
                );
            })),
        );
    } else if row.how != ChangeHow::Same {
        let word = if row.how == ChangeHow::Set {
            "value"
        } else {
            "amount"
        };
        let number_of = of.clone();
        let mut stepper = kit::Stepper::new(
            ElementId::Name(format!("changes-number:{label_words}:{key}").into()),
            format!("{label_words}: {word}"),
            row.number,
            row.range.clone(),
        )
        .well(NUMBER_WELL)
        .on_change(kit::on_edit(cx, move |root, number: &i64| {
            root.app
                .encounters
                .edit_changes(&number_of, ChangeEdit::Number(label_words, *number));
        }));
        if row.how == ChangeHow::Add {
            // Zero changes nothing: an amount's steps go over it (`change_stepper`).
            stepper = stepper.change();
        }
        line = line.child(stepper);
    }
    if row.how == ChangeHow::Same
        && let Some(value) = row.inherited
    {
        line = line.child(kit::secondary_text(if row.label == "Initiative bonus" {
            format!("({value:+})")
        } else {
            format!("({value})")
        }));
    }
    let mut block = kit::v_flex().gap(XS).child(line);
    if let Some(preview) = &row.preview {
        block = block.child(div().pl(LABEL_WIDTH + S).child(match row.fault {
            // An invalid value marks the place where the DM typed it.
            Some(_) => kit::text(
                Type::Small,
                c.result.error,
                format!("{} {preview}", icons::ERROR),
            ),
            None => kit::secondary_text(preview.clone()),
        }));
    }
    if let Some(fault) = &row.fault {
        // The reason sits under its own field, at the field's left edge.
        block = block.child(
            div()
                .pl(LABEL_WIDTH + S)
                .child(kit::Message::new(kit::Tone::Error, fault.clone()).small()),
        );
    }
    block
}

/// The run's condition choices, the Other effects with Remove, and the field that adds one
/// (`conditions_row`).
fn conditions_block(
    root: &SplatRoot,
    of: &ChangesOf,
    key: &str,
    conditions: &[String],
    cx: &mut Context<SplatRoot>,
) -> Div {
    let same = splat_content::content::overrides::same_condition;
    let mut grid = kit::flex_row().flex_wrap().gap(XS).max_w(FORM_WIDTH);
    for (_, name) in splat_party::combat_sync::CONDITIONS.iter() {
        let selected = conditions.iter().any(|c| same(c, name));
        let name = *name;
        grid = grid.child(
            div().w(px(170.0)).flex_none().child(
                kit::Button::quiet(
                    ElementId::Name(format!("changes-condition:{name}:{key}").into()),
                    name,
                )
                .icon(if selected { icons::OK } else { icons::ADD })
                .density(Density::Read)
                .selected(selected)
                .on_click(edit(cx, of, move || ChangeEdit::Condition(name.to_owned()))),
            ),
        );
    }
    let official = |c: &str| {
        splat_party::combat_sync::CONDITIONS
            .iter()
            .any(|(_, name)| same(c, name))
    };
    let mut column = kit::v_flex().gap(XS).child(grid);
    let customs: Vec<&String> = conditions.iter().filter(|c| !official(c)).collect();
    if !customs.is_empty() {
        column = column
            .child(kit::gap(S))
            .child(kit::text::group_label("Other effects", 0));
    }
    for custom in customs {
        let gone = custom.clone();
        column = column.child(
            kit::h_flex()
                .gap(S)
                .max_w(FORM_WIDTH)
                .min_h(Density::Read.control())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(kit::body_text(custom.clone())),
                )
                .child(
                    kit::IconButton::new(
                        ElementId::Name(format!("changes-effect:{custom}:{key}").into()),
                        icons::REMOVE,
                        format!("Remove {custom}"),
                    )
                    .on_click(edit(cx, of, move || {
                        ChangeEdit::RemoveCondition(gone.clone())
                    })),
                ),
        );
    }
    let typed = root
        .pages
        .encounters
        .other_effects
        .get(key)
        .cloned()
        .unwrap_or_default();
    let add = {
        let (of, key) = (of.clone(), key.to_owned());
        move |root: &mut SplatRoot| {
            let words = root
                .pages
                .encounters
                .other_effects
                .remove(&key)
                .unwrap_or_default();
            if !words.trim().is_empty() {
                root.app
                    .encounters
                    .edit_changes(&of, ChangeEdit::AddCondition(words));
            }
        }
    };
    let typing = key.to_owned();
    let click = add.clone();
    let review = root.pages.encounters.review_choice.as_deref() == Some(key);
    column.child(
        kit::h_flex()
            .gap(XS)
            .max_w(FORM_WIDTH)
            .child(
                div().flex_1().child(
                    kit::TextField::new(
                        ElementId::Name(format!("changes-other-effect:{key}").into()),
                        typed.clone(),
                    )
                    .name("Other effect")
                    .focus(review)
                    .clearable(
                        ElementId::Name(format!("clear-effect:{key}").into()),
                        "Clear effect",
                    )
                    .placeholder("Other effect…")
                    .on_change(kit::on_edit(cx, move |root, words: &str| {
                        root.pages
                            .encounters
                            .other_effects
                            .insert(typing.clone(), words.to_owned());
                    }))
                    .on_enter(super::editor::on_key(cx, add))
                    .on_escape(close_on_escape(cx)),
                ),
            )
            .child(
                kit::Button::secondary(
                    ElementId::Name(format!("changes-other-effect-add:{key}").into()),
                    "Add",
                )
                .density(Density::Read)
                .blocked(typed.trim().is_empty().then_some("Type an effect first."))
                .on_click(kit::clicked(cx, move |root| {
                    click(root);
                })),
            )
            // The scroll takes the last request. Reveal the whole row after the
            // focused input has asked for its caret, also on a mouse press.
            .children(review.then(|| kit::reveal::reveal(kit::reveal::Align::Top))),
    )
}

/// A row's or member's missing-creature picker (`replace_missing_creature`): a search, `Replace
/// all` when several rows name it, and five creatures, each with `Use`.
pub(super) fn replacement(
    root: &mut SplatRoot,
    key: &str,
    count: usize,
    name: &str,
    on_use: impl Fn(&mut SplatRoot, uuid::Uuid, bool) + Clone + 'static,
    cx: &mut Context<SplatRoot>,
) -> Div {
    const PAGE: usize = 5;
    let (query, all, start) = root
        .pages
        .encounters
        .replacing
        .get(key)
        .cloned()
        .unwrap_or_else(|| (String::new(), true, 0));
    let (rows, start, total) = root.app.encounters.replacement_rows(&query, start, PAGE);
    let typing = key.to_owned();
    let field_id = ElementId::Name(format!("replacement-search:{key}").into());
    let owner = ElementId::Name(format!("replacement-choice:{key}:{start}:{query}").into());
    let active = super::common::active_choice(root, &owner, rows.len());
    let ids: Vec<_> = rows
        .iter()
        .map(|row| row.unavailable.is_none().then_some(row.id))
        .collect();
    let use_result = on_use.clone();
    let input = kit::TextField::new(field_id, query)
        .search()
        .name("Replacement creature")
        .clearable(
            ElementId::Name(format!("replacement-clear:{key}").into()),
            "Clear replacement search",
        )
        .placeholder("Choose another creature…")
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            root.pages
                .encounters
                .replacing
                .insert(typing.clone(), (words.to_owned(), all, 0));
        }));
    let field = super::common::picker_keys(
        input,
        owner,
        rows.len(),
        move |root, index| {
            if let Some(id) = ids[index] {
                use_result(root, id, all);
            }
        },
        cx,
    );
    let mut block = kit::v_flex().gap(XS).pb(S).child(field);
    if total == 0 {
        block = block.child(kit::help(crate::design::no_matches("creatures")));
    }
    if total > PAGE {
        let owner = key.to_owned();
        let end = start + rows.len();
        block = block.child(
            kit::Pager::new(
                ElementId::Name(format!("replacements:{key}").into()),
                start.checked_sub(PAGE),
                (end < total).then_some(end),
            )
            .count(format!("{}–{end} of {total}", start + 1))
            .icons(
                "replacements",
                kit::on_edit(cx, move |root, &target| {
                    root.pages
                        .encounters
                        .replacing
                        .entry(owner.clone())
                        .or_insert_with(|| (String::new(), true, 0))
                        .2 = target;
                }),
            ),
        );
    }
    if count > 1 {
        let toggling = key.to_owned();
        block = block.child(
            kit::Checkbox::new(
                ElementId::Name(format!("replacement-all:{key}").into()),
                format!("Replace all {count} {name} rows"),
                all,
            )
            .on_click(kit::clicked(cx, move |root| {
                let entry = root
                    .pages
                    .encounters
                    .replacing
                    .entry(toggling.clone())
                    .or_insert_with(|| (String::new(), true, 0));
                entry.1 ^= true;
            })),
        );
    }
    for (at, row) in rows.into_iter().enumerate() {
        let id = row.id;
        let use_it = on_use.clone();
        let detail = super::editor::stat_cells(&row.detail, row.hp_missing);
        block = block.child(
            kit::h_flex()
                .gap(L)
                .min_h(Density::Scan.row())
                .children(
                    (active == at && root.pages.encounters.reveal_choice.take())
                        .then(|| kit::reveal::reveal(kit::reveal::Align::Least)),
                )
                .child(
                    kit::v_flex()
                        .flex_1()
                        .min_w_0()
                        // The package follows the name, as in Add participants' results.
                        .child(
                            kit::flex_row()
                                .items_baseline()
                                .child(kit::body_text(row.name.clone()))
                                .children(row.source.clone().map(|s| {
                                    div().ml(XS).ty_small_muted().whitespace_nowrap().child(s)
                                })),
                        )
                        .child(kit::flex_row().ty_small_muted().children(detail)),
                )
                .child(
                    kit::Button::quiet(
                        ElementId::Name(format!("replacement-use:{key}:{id}").into()),
                        "Use",
                    )
                    .name(format!("Use {}", row.name))
                    .selected(active == at)
                    .density(Density::Read)
                    .blocked(row.unavailable.clone())
                    .on_click(kit::clicked(cx, move |root| {
                        use_it(root, id, all);
                    })),
                ),
        );
    }
    block
}

trait SmallMuted {
    fn ty_small_muted(self) -> Self;
}

impl SmallMuted for Div {
    fn ty_small_muted(self) -> Self {
        use crate::gui::theme::TypeExt as _;
        self.ty(Type::Small)
            .text_color(colors().muted)
            .whitespace_nowrap()
            .overflow_hidden()
    }
}

/// Each change with the value it replaces, as the editors and the run say it (`change_rows`):
/// what the DM adds by hand first, in `Body`, then the rest in `Small`, a gap between them.
/// Each row is its label in muted words, then what it does in the changed colour.
pub(super) fn change_rows(rows: &[(String, String, bool)]) -> Div {
    let c = colors();
    let (by_hand, applied): (Vec<_>, Vec<_>) = rows.iter().partition(|row| row.2);
    let separate = !by_hand.is_empty() && !applied.is_empty();
    let mut block = kit::v_flex();
    for (at, (label, preview, by_hand_row)) in by_hand.iter().chain(&applied).enumerate() {
        if separate && at == by_hand.len() {
            block = block.child(kit::gap(S));
        }
        let ty = if *by_hand_row {
            Type::Body
        } else {
            Type::Small
        };
        block = block.child(kit::target(
            kit::flex_row()
                .flex_wrap()
                .child(kit::text(ty, c.muted, format!("{label}: ")))
                .child(kit::text(ty, c.participant.changed, preview.clone())),
            format!("{label}: {preview}"),
        ));
    }
    block
}
