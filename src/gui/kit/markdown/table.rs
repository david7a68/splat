//! A reader table: columns as wide as their words without
//! breaking a word, shrunk toward their longest word when the reader is narrower, a rule under
//! each row and a heavier look for the header, no stripes. A table that still does not fit says
//! so and scrolls sideways under its fixed first column, whose rule then runs through the header
//! and the rows. A rollable table keeps a slot for the dice mark before every row's range.
use super::parse::Table;
use crate::gui::icons;
use crate::gui::kit::{flex_row, v_flex};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{HAIRLINE_WIDTH, M, SCROLL_BAR_WIDTH, Type, TypeExt, XS, colors};
use gpui::{
    AnyElement, Div, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled, TextRun,
    Window, div, prelude::*, px,
};

use crate::gui::{
    kit::{self, menu},
    theme::{FOCUS_WIDTH, MIN_TARGET, RADIUS_CONTROL},
};
use gpui::{App, EntityId, MouseButton, StyledText};
use splat_content_ui::note_editor::table::{Cell, Delete, Insert, Table as Grid};
use std::{cell::RefCell, rc::Rc};

pub(crate) enum Action {
    Insert(Insert),
    Delete(Delete),
    Source,
    Fallback,
}
type Act = Rc<dyn Fn(Cell, Action, &mut Window, &mut App)>;
type Owner = (EntityId, splat_content_ui::note_editor::Revision);
pub(crate) struct Editor {
    pub owner: Owner,
    pub active: Option<Cell>,
    pub input_height: Pixels,
    pub reveal: bool,
    pub act: Act,
}

pub(crate) fn menu_id(owner: Owner, cell: Cell) -> ElementId {
    SharedString::from(format!(
        "table-{owner:?}-{}-{}-{}",
        cell.table, cell.row, cell.column
    ))
    .into()
}

const INSERTIONS: [(Insert, &str, &str); 4] = [
    (Insert::Above, "up", "Insert row above"),
    (Insert::Below, "down", "Insert row below"),
    (Insert::Left, "left", "Insert column left"),
    (Insert::Right, "right", "Insert column right"),
];

pub(crate) fn insertion(key: &str) -> Option<Insert> {
    INSERTIONS
        .into_iter()
        .find(|&(_, arrow, _)| arrow == key)
        .map(|(how, _, _)| how)
}

pub(crate) fn cell_menu(
    mut layer: menu::LayerMenu,
    cell: Cell,
    editor: &Editor,
    rectangular: bool,
    columns: usize,
    separate: bool,
) -> menu::LayerMenu {
    for (how, key, label) in INSERTIONS {
        let blocked = match how {
            Insert::Above if cell.row == 0 => Some("The header must stay first."),
            Insert::Left | Insert::Right if !rectangular => Some("Edit uneven rows as source."),
            _ => None,
        };
        let act = editor.act.clone();
        let item = menu::MenuItem::new(label);
        let item = if separate && how == Insert::Above {
            item.rule_before()
        } else {
            item
        };
        layer = layer.item(
            item.key(kit::Chord::CtrlAlt(key).words())
                .blocked(blocked)
                .on_click(move |_, window, cx| act(cell, Action::Insert(how), window, cx)),
        );
    }
    for (how, label, blocked) in [
        (
            Delete::Row,
            "Delete row",
            (cell.row == 0).then_some("Keep the header row."),
        ),
        (
            Delete::Column,
            "Delete column",
            if !rectangular {
                Some("Edit uneven rows as source.")
            } else {
                (columns == 1).then_some("Keep at least one column.")
            },
        ),
    ] {
        let act = editor.act.clone();
        let item = menu::MenuItem::new(label);
        let item = if how == Delete::Row {
            item.rule_before()
        } else {
            item
        };
        layer = layer.item(
            item.blocked(blocked)
                .on_click(move |_, window, cx| act(cell, Action::Delete(how), window, cx)),
        );
    }
    let act = editor.act.clone();
    layer.item(
        menu::MenuItem::new("Edit table as source")
            .rule_before()
            .on_click(move |_, window, cx| act(cell, Action::Source, window, cx)),
    )
}

const TABLE_GROUP: &str = "editable-table";
const CELL_GROUP: &str = "table-cell";

fn buttons(row: usize, column: usize) -> Pixels {
    MIN_TARGET * (usize::from(row == 0) + usize::from(column == 0)) as f32
}

/// Both the button and the table report their positions in this frame. Draw the
/// insertion edge over the visible rows, including the pinned column.
type Preview = Rc<std::cell::Cell<Option<(bool, Pixels)>>>;
fn plus(
    preview: &Preview,
    editor: &Editor,
    recorder: &super::source::Recorder,
    cell: Cell,
    how: Insert,
    strip_offset: Option<Pixels>,
) -> AnyElement {
    let strip = strip_offset.is_some();
    let c = colors();
    let down = how == Insert::Below;
    let name: SharedString = match (strip, down) {
        (true, true) => "Add row".into(),
        (true, false) => "Add column".into(),
        (false, true) => format!("Insert row below row {}", cell.row + 1).into(),
        (false, false) => {
            format!("Insert column to the right of column {}", cell.column + 1).into()
        }
    };
    let act = editor.act.clone();
    let show = strip && editor.active.is_some_and(|a| a.table == cell.table);
    let mark = if !strip && cell.row == 0 && cell.column == 0 {
        if down { "+↓" } else { "+→" }
    } else {
        "+"
    };
    let preview = preview.clone();
    let button = div()
        .id(SharedString::from(format!(
            "{:?}-{cell:?}-{how:?}-{strip}",
            editor.owner
        )))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .ty(Type::Small)
        .text_color(c.muted)
        .cursor_pointer()
        .rounded(RADIUS_CONTROL)
        .role(gpui::Role::Button)
        .aria_label(name.clone())
        .when(!show, |d| {
            d.invisible()
                .group_hover(if strip { TABLE_GROUP } else { CELL_GROUP }, |s| {
                    s.visible()
                })
        })
        .when(!strip, |d| d.size(MIN_TARGET))
        .when_some(strip_offset, |d, lane| {
            d.bg(c.selected)
                .absolute()
                .when(down, |d| {
                    d.bottom(lane).left_0().right(MIN_TARGET).h(MIN_TARGET)
                })
                .when(!down, |d| {
                    d.right_0().top_0().bottom(MIN_TARGET + lane).w(MIN_TARGET)
                })
        })
        .hover(move |s| s.bg(c.selected).text_color(c.accent))
        .child(kit::on_prepaint(move |bounds, window, _| {
            let point = window.mouse_position();
            if bounds.contains(&point) && window.content_mask().bounds.contains(&point) {
                let edge = match (strip, down) {
                    (true, true) => bounds.top(),
                    (true, false) => bounds.left(),
                    (false, true) => bounds.bottom(),
                    (false, false) => bounds.right(),
                };
                preview.set(Some((down, edge)));
            }
        }))
        .tooltip(kit::tooltip::tip(name.clone()))
        .on_click(move |_, window, cx| act(cell, Action::Insert(how), window, cx))
        .child(mark);
    kit::target(recorder.control(button), name).into_any_element()
}

/// The space between columns.
pub(crate) const TABLE_GAP: Pixels = M;

/// The hint over a table that scrolls sideways.
pub(crate) const MORE_COLUMNS: &str = "More columns: scroll sideways or use Shift+wheel.";

/// A table laid out for a width.
pub(super) struct Laid {
    pub grid: Option<Grid>,
    rectangular: bool,
    /// The columns and the gaps between them, without spare room on the right.
    pub width: Pixels,
    pub widths: Vec<Pixels>,
    pub heights: Vec<Pixels>,
    pub scrolls: bool,
    /// The dice mark's slot before the first column's words, for a rollable table.
    pub slot: Pixels,
}

/// One run of `role` over all of `text`.
fn run(text: &str, role: Type) -> Vec<TextRun> {
    vec![TextRun {
        len: text.len(),
        font: role.font(),
        color: colors().text,
        background_color: None,
        underline: None,
        strikethrough: None,
    }]
}

pub(super) fn cell_runs(
    table: &Table,
    row: usize,
    position: usize,
    role: Type,
    editable: bool,
) -> Vec<TextRun> {
    let looks = table.cell_looks(row, position);
    if looks.is_empty() {
        return run(table.cell(row, position), role);
    }
    let mut runs = super::look_runs(looks);
    // Only an editable cell has a way to follow its links. Other tables
    // allow text selection only, including those in embedded previews.
    if !editable {
        for run in &mut runs {
            if run.underline.take().is_some() {
                run.color = colors().text;
            }
        }
    }
    runs
}

/// The width `text` takes on one line in `role`.
fn line_width(text: &str, role: Type, window: &Window) -> Pixels {
    if text.is_empty() {
        return px(0.0);
    }
    window
        .text_system()
        .shape_line(
            SharedString::from(text.to_owned()),
            role.size_px(),
            &run(text, role),
            None,
        )
        .width
        .ceil()
}

/// How many lines `text` takes in `role`, wrapped at `width`.
fn lines(text: &str, role: Type, runs: &[TextRun], width: Pixels, window: &Window) -> usize {
    if text.is_empty() {
        return 1;
    }
    window
        .text_system()
        .shape_text(
            SharedString::from(text.to_owned()),
            role.size_px(),
            runs,
            Some(width.max(px(1.0))),
            None,
        )
        .map_or(1, |shaped| {
            shaped
                .iter()
                .map(|line| line.wrap_boundaries().len() + 1)
                .sum::<usize>()
                .max(1)
        })
}

/// Fit columns to their words without breaking a word; a table that cannot fit those widths
/// scrolls.
pub(super) fn lay_out(
    table: &Table,
    available: Pixels,
    window: &Window,
    grid: Option<Grid>,
    previous: Option<&[Pixels]>,
) -> Laid {
    let edit = grid.is_some();
    let available = if edit {
        available - MIN_TARGET
    } else {
        available
    };
    let rectangular = grid.as_ref().is_some_and(Grid::rectangular);
    let count = table.columns.len();
    if count == 0 || table.rows.is_empty() {
        return Laid {
            grid,
            rectangular,
            width: px(0.),
            widths: Vec::new(),
            heights: Vec::new(),
            scrolls: false,
            slot: px(0.0),
        };
    }
    let measure = |text: &str| line_width(text, Type::StatLabel, window) + XS;
    let mut natural = vec![px(1.0); count];
    let mut floor = vec![px(1.0); count];
    for row in 0..table.rows.len() {
        for (position, (natural, floor)) in natural.iter_mut().zip(&mut floor).enumerate() {
            let cell = table.cell(row, position);
            let extra = if edit {
                buttons(row, position) + XS * 2.
            } else {
                px(0.)
            };
            *natural = (*natural).max(measure(cell) + extra);
            if edit {
                *floor = (*floor).max(MIN_TARGET + extra)
            }
            if row == 0 && previous.is_none() {
                *floor = (*floor).max(measure(cell) + extra);
            }
            for word in cell.split_whitespace() {
                *floor = (*floor).max(measure(word) + extra);
            }
        }
    }
    for (width, min) in natural.iter_mut().zip(&floor) {
        *width = (*width).max(*min)
    }
    let gaps = TABLE_GAP * count.saturating_sub(1) as f32;
    let room = (available - gaps - XS).max(px(1.0));
    let total: Pixels = natural.iter().copied().fold(px(0.0), |a, b| a + b);
    let floors: Pixels = floor.iter().copied().fold(px(0.0), |a, b| a + b);
    let mut widths = if let Some(held) = previous {
        // Wrap at the current width except where a new word would be cut off.
        held.iter()
            .zip(&floor)
            .map(|(&width, &min)| width.max(min))
            .collect()
    } else if total <= room {
        natural
    } else if floors >= room {
        floor
    } else {
        let share = (room - floors) / (total - floors).max(px(1.0));
        natural
            .iter()
            .zip(&floor)
            .map(|(natural, floor)| *floor + (*natural - *floor) * share)
            .collect()
    };
    // A rollable table's first column holds the dice mark's slot before its words.
    let slot = if table.rolls.is_some() {
        let font = Type::icons();
        let glyph = window
            .text_system()
            .shape_line(
                SharedString::new_static(icons::DICE),
                Type::Stat.size_px(),
                &[TextRun {
                    len: icons::DICE.len(),
                    font,
                    color: colors().text,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            )
            .width;
        (glyph + line_width(" ", Type::Stat, window).max(px(3.0))).ceil()
    } else {
        px(0.0)
    };
    if slot > px(0.0) {
        for row in 0..table.rows.len() {
            let role = if row == 0 {
                Type::StatLabel
            } else {
                Type::Stat
            };
            widths[0] = widths[0].max(line_width(table.cell(row, 0), role, window) + slot + XS);
        }
    }
    let heights = (0..table.rows.len())
        .map(|row| {
            let role = if row == 0 {
                Type::StatLabel
            } else {
                Type::Stat
            };
            let tallest = (0..count)
                .map(|position| {
                    let width = if position == 0 {
                        widths[0] - slot
                    } else {
                        widths[position]
                    };
                    lines(
                        table.cell(row, position),
                        role,
                        &cell_runs(table, row, position, role, edit),
                        if edit {
                            width - buttons(row, position) - XS * 2.
                        } else {
                            width
                        },
                        window,
                    )
                })
                .max()
                .unwrap_or(1);
            role.line_px() * tallest as f32 + XS * 2.0 + HAIRLINE_WIDTH
        })
        .collect();
    let width = widths.iter().copied().fold(px(0.0), |a, b| a + b) + gaps;
    Laid {
        grid,
        rectangular,
        width,
        widths,
        heights,
        scrolls: width > available,
        slot,
    }
}

/// The table, drawn from its layout. `matched` is the rolled row (0 is the header).
pub(super) fn draw(
    (id, at): (ElementId, usize),
    table: &Table,
    laid: &Laid,
    matched: Option<usize>,
    source: Option<(&super::source::Recorder, &super::source::BlockSource)>,
    (editor, area, spelling): (Option<&Editor>, Option<AnyElement>, bool),
    (window, cx): (&Window, &App),
) -> AnyElement {
    let c = colors();
    if laid.widths.is_empty() {
        return div().into_any_element();
    }
    let area = RefCell::new(area);
    let preview = Preview::default();
    let editing = editor
        .zip(laid.grid.as_ref())
        .zip(source)
        .map(|((editor, grid), (recorder, _))| (editor, grid, recorder));
    // A short label can open to many lines of Markdown. The pinned column and
    // scrolling columns need the same height even when only one contains the input.
    let height = |row: usize| {
        let base = laid.heights[row];
        if let Some((editor, grid, _)) = editing
            && editor
                .active
                .is_some_and(|cell| cell.table == grid.range.start && cell.row == row)
        {
            return base.max(editor.input_height + XS * 2. + HAIRLINE_WIDTH);
        }
        base
    };
    // Each cell's bounds, for a find's mark on it (`Presses::tint_found`).
    let place = |row: usize, position: usize, cell: Div| -> Div {
        match source {
            Some((recorder, _)) => {
                let recorder = recorder.clone();
                cell.relative()
                    .child(kit::on_prepaint(move |bounds, window, _| {
                        let visible = bounds.intersect(&window.content_mask().bounds);
                        if !visible.is_empty() {
                            recorder.cell(visible, row, position);
                        }
                    }))
            }
            None => cell,
        }
    };
    let cell = |row: usize, position: usize| -> Div {
        let role = if row == 0 {
            Type::StatLabel
        } else {
            Type::Stat
        };
        let words = SharedString::from(table.cell(row, position).to_owned());
        let styled = || {
            StyledText::new(words.clone()).with_runs(cell_runs(
                table,
                row,
                position,
                role,
                editing.is_some(),
            ))
        };
        if let Some((editor, grid, recorder)) = editing
            && let Some(content) = grid.words(grid.cell(row, position))
        {
            let cell = grid.cell(row, position);
            let active = editor.active == Some(cell);
            let id = menu_id(editor.owner, cell);
            let popup = menu::is_open(&id, window, cx).then(|| {
                cell_menu(
                    menu::LayerMenu::new(id.clone()),
                    cell,
                    editor,
                    laid.rectangular,
                    grid.columns(),
                    false,
                )
            });
            let mut root = flex_row()
                .relative()
                .group(CELL_GROUP)
                .w(laid.widths[position])
                .flex_none()
                .when(laid.scrolls, |d| d.h(height(row) - HAIRLINE_WIDTH))
                .when(!laid.scrolls, |d| d.min_h(height(row) - HAIRLINE_WIDTH))
                .my(-XS)
                .items_center()
                .ty(role)
                .text_color(c.text)
                .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    menu::open_popup(id.clone(), window, cx);
                });
            // Keep the inset when typing. A rule in the gap shows the columns of a blank table.
            if position > 0 && !(position == 1 && laid.scrolls) {
                root = root.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(-TABLE_GAP / 2.)
                        .w(HAIRLINE_WIDTH)
                        .bg(c.hairline),
                );
            }
            let body = div().flex_1().min_w_0().mx(XS).overflow_hidden();
            if let Some(area) = active.then(|| area.borrow_mut().take()).flatten() {
                root = root
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(RADIUS_CONTROL)
                            .border(FOCUS_WIDTH)
                            .border_color(c.focus),
                    )
                    .child(body.child(area))
                    .when(laid.scrolls && position > 0 && editor.reveal, |root| {
                        root.child(kit::reveal::reveal(kit::reveal::Align::Least))
                    });
            } else {
                let text = styled();
                let layout = text.layout().clone();
                let map = table
                    .sources
                    .get(row)
                    .and_then(|r| r.get(position))
                    .cloned()
                    .unwrap_or_default();
                let recorder = recorder.clone();
                let line = source.and_then(|(_, block)| block.rows.get(row).copied());
                let start = content.start;
                let shown = body.child(text);
                #[cfg(test)]
                let shown = kit::shown_text(shown, &words);
                root = root
                    .child(shown)
                    .child(kit::on_prepaint(move |bounds, window, _| {
                        let Some(line) = line else { return };
                        recorder.editable(
                            line,
                            super::source::Editable {
                                start: super::source::SourceByte(start),
                                visible: bounds.intersect(&window.content_mask().bounds),
                                bounds,
                                cell,
                                layout: layout.clone(),
                                words: words.clone(),
                                map: map.clone(),
                            },
                        );
                    }));
            }
            let insert = |how| plus(&preview, editor, recorder, cell, how, None);
            if position == 0 {
                root = root.child(insert(Insert::Below));
            }
            if row == 0 && laid.rectangular {
                root = root.child(insert(Insert::Right));
            }
            return root.when_some(popup, |root, popup| {
                root.child(div().absolute().bottom_0().w_full().child(popup))
            });
        }
        let skip = spelling.then(|| {
            table
                .sources
                .get(row)
                .and_then(|cells| cells.get(position))
                .map(|map| map.skip_spelling.clone())
                .unwrap_or_default()
        });
        if position == 0 && laid.slot > px(0.0) {
            // The rolled row's mark sits in the slot; every row's range starts after it.
            return div()
                .w(laid.widths[0])
                .flex_none()
                .flex()
                .flex_row()
                .child(
                    div()
                        .w(laid.slot)
                        .flex_none()
                        .when(matched == Some(row) && row > 0, |slot| {
                            slot.child(super::super::icon(icons::DICE, Type::Stat, c.text))
                        }),
                )
                .child(div().flex_1().min_w_0().ty(role).text_color(c.text).child({
                    let shown = div().child(super::select::cell(
                        words.clone(),
                        styled(),
                        at,
                        row * table.columns.len() + position,
                        skip,
                    ));
                    #[cfg(test)]
                    let shown = super::super::shown_text(shown, &words);
                    shown
                }));
        }
        div()
            .w(laid.widths[position])
            .flex_none()
            .ty(role)
            .text_color(c.text)
            .child({
                let shown = div().child(super::select::cell(
                    words.clone(),
                    styled(),
                    at,
                    row * table.columns.len() + position,
                    skip,
                ));
                #[cfg(test)]
                let shown = super::super::shown_text(shown, &words);
                shown
            })
    };
    let row = |row: usize, positions: std::ops::Range<usize>| -> Div {
        flex_row()
            .gap(TABLE_GAP)
            .when(editing.is_none() || laid.scrolls, |d| d.h(height(row)))
            .when(editing.is_some() && !laid.scrolls, |d| d.min_h(height(row)))
            .py(XS)
            .border_b(HAIRLINE_WIDTH)
            .border_color(c.hairline)
            .when(matched == Some(row) && row > 0, |line| line.bg(c.selected))
            .when_some(source, |line, (presses, block)| {
                let Some(start) = block.rows.get(row).copied() else {
                    return line;
                };
                // The row's own bytes: to the next row's start, the last to the block's end.
                let end = block.rows.get(row + 1).copied().unwrap_or(block.range.end);
                let presses = presses.clone();
                let range = block.range.clone();
                line.relative()
                    .child(kit::on_prepaint(move |bounds, window, _| {
                        presses.row(
                            bounds,
                            range.clone(),
                            start..end,
                            super::source::Look::Table(
                                bounds.intersect(&window.content_mask().bounds),
                            ),
                        );
                    }))
            })
            .children(positions.map(|position| place(row, position, cell(row, position))))
    };
    let count = laid.widths.len();
    let rows = 0..table.rows.len();
    let lane = SCROLL_BAR_WIDTH + XS;
    let wrap = |body: Div| {
        let Some((editor, grid, recorder)) = editing else {
            return body.into_any_element();
        };
        let bar = if laid.scrolls { lane } else { px(0.) };
        let strip = |row, column, how| {
            plus(
                &preview,
                editor,
                recorder,
                grid.cell(row, column),
                how,
                Some(bar),
            )
        };
        let mut root = div()
            .group(TABLE_GROUP)
            .relative()
            .pr(MIN_TARGET)
            .when(!laid.scrolls, |d| d.pb(MIN_TARGET))
            .when(laid.scrolls, |d| d.w_full())
            .when(!laid.scrolls, |d| d.w(laid.width + MIN_TARGET))
            .child(body)
            .child(strip(grid.rows() - 1, 0, Insert::Below));
        if laid.rectangular {
            root = root.child(strip(0, count - 1, Insert::Right));
        }
        let preview = preview.clone();
        root.child(kit::on_paint(move |bounds, window, _| {
            if let Some((down, at)) = preview.get() {
                let mut line = bounds;
                line.size.width -= MIN_TARGET;
                line.size.height -= MIN_TARGET + bar;
                if down {
                    line.origin.y = at - FOCUS_WIDTH;
                    line.size.height = FOCUS_WIDTH;
                } else {
                    line.origin.x = at - FOCUS_WIDTH;
                    line.size.width = FOCUS_WIDTH;
                }
                window.paint_quad(gpui::fill(line, c.accent));
            }
        }))
        .into_any_element()
    };
    if !laid.scrolls {
        return wrap(v_flex().children(rows.map(|at| row(at, 0..count))));
    }
    // The first column stays; the others scroll sideways under its rule. The scroll bar has its
    // own lane below the last row, so it never covers a cell's words.
    let lane = if editing.is_some() {
        lane + MIN_TARGET
    } else {
        lane
    };
    let columns = |range: std::ops::Range<usize>| Pinned {
        header: row(0, range.clone()).into_any_element(),
        rows: v_flex()
            .children(rows.clone().skip(1).map(|at| row(at, range.clone())))
            .into_any_element(),
    };
    let body = flex_row()
        .w_full()
        .child(
            crate::gui::kit::v_flex()
                .flex_none()
                .pb(lane)
                .border_r(HAIRLINE_WIDTH)
                .border_color(c.hairline)
                .child(columns(0..1)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pl(TABLE_GAP)
                .child(super::super::scroll::sideways(
                    id,
                    v_flex().pb(lane).child(columns(1..count)),
                )),
        );
    v_flex()
        .w_full()
        .child(kit::target(kit::secondary_text(MORE_COLUMNS), MORE_COLUMNS))
        .child(wrap(body))
        .into_any_element()
}

/// One half of a wide grid. Keep the header in the layout so it still sizes
/// its columns. Move its one live copy and clip the rows below it, for both
/// hit testing and drawing. The sideways offset is inherited by both.
struct Pinned {
    header: AnyElement,
    rows: AnyElement,
}

impl gpui::Element for Pinned {
    type RequestLayoutState = gpui::LayoutId;
    type PrepaintState = gpui::ContentMask<Pixels>;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, gpui::LayoutId) {
        let header = self.header.request_layout(window, cx);
        let rows = self.rows.request_layout(window, cx);
        let style = gpui::Style {
            display: gpui::Display::Flex,
            flex_direction: gpui::FlexDirection::Column,
            ..Default::default()
        };
        (window.request_layout(style, [header, rows], cx), header)
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<Pixels>,
        header: &mut gpui::LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let height = window.layout_bounds(*header).size.height;
        let mut mask = window.content_mask();
        let dy = (mask.bounds.top() - bounds.top())
            .clamp(px(0.), (bounds.size.height - height).max(px(0.)));
        window.with_element_offset(gpui::point(px(0.), dy), |window| {
            self.header.prepaint(window, cx)
        });
        let skip = (bounds.top() + dy + height - mask.bounds.top())
            .clamp(px(0.), mask.bounds.size.height.max(px(0.)));
        mask.bounds.origin.y += skip;
        mask.bounds.size.height -= skip;
        window.with_content_mask(Some(mask), |window| self.rows.prepaint(window, cx));
        mask
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<Pixels>,
        _: &mut gpui::LayoutId,
        mask: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.header.paint(window, cx);
        window.with_content_mask(Some(*mask), |window| self.rows.paint(window, cx));
    }
}
