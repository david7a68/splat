//! A table under its rows: its Roll button, the DM's own roll, and the result.
use super::parse::{self, Control};
use super::{Draw, source, table};
use crate::gui::icons;
use crate::gui::kit::{self, Button, Copied, flex_row, v_flex, wrapping_row};
use crate::gui::theme::{Density, S, Type, XXL, colors};
use crate::roll_table::{self, RollResult, TableAct, TableKey};
use gpui::{
    AnyElement, App, IntoElement, ParentElement, Pixels, Styled, Window, div, prelude::*, px,
};
use splat_content_ui::note_editor::table::Table;
use std::hash::{BuildHasher as _, BuildHasherDefault, DefaultHasher};
use std::rc::Rc;

pub(crate) const YOUR_ROLL: &str = "Your roll";
/// The harness's names for a result line and for a table.
pub(crate) const ROLL_RESULT: &str = "Table roll result";
pub(crate) const TABLE: &str = "Markdown table";
pub(crate) const ADD_TO_ROLL_TABLES: &str = "Add to roll tables";

fn warning(words: &str) -> AnyElement {
    let message = kit::Message::new(kit::Tone::Warning, words.to_owned());
    message.small().into_any_element()
}

impl Draw {
    /// A table's columns, kept for the width they were laid out at.
    pub(super) fn laid_table(
        &self,
        at: usize,
        table: &parse::Table,
        width: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> Rc<table::Laid> {
        if let Some((kept, laid)) = self.kept.read(cx).tables.get(&at)
            && (*kept - width).abs() <= px(0.5)
        {
            return laid.clone();
        }
        let grid = || {
            let source = self.source[at].as_ref()?;
            let grid = Table::read(&self.doc.source, source.range.clone())?;
            (self.doc.table_editor.is_some()
                && !table.compact
                && table.rolls.is_none()
                && grid.rows() == table.rows.len()
                && table.columns == grid.columns())
            .then_some(grid)
        };
        let grid = grid();
        let start = grid.as_ref().map(|grid| grid.range.start);
        let editing = self.kept.read(cx).editing.clone().filter(|(room, laid)| {
            let same = laid.grid.as_ref().map(|grid| grid.range.start) == start;
            *room == width && start.is_some() && same && laid.widths.len() == table.columns
        });
        let previous = editing.as_ref().map(|(_, laid)| laid.widths.as_slice());
        let laid = Rc::new(table::lay_out(table, width, window, grid, previous));
        self.kept
            .update(cx, |kept, _| kept.tables.insert(at, (width, laid.clone())));
        laid
    }

    /// A table keeps its roll while the words around it change.
    fn roll_key(&self, at: usize, key: &str) -> TableKey {
        let same = |block: &&parse::Block| {
            matches!(block, parse::Block::Table(table)
                if table.rolls.as_ref().is_some_and(|rolls| matches!(rolls, Ok(rolls) if rolls.marker.key == key)))
        };
        let nth = self.blocks[..at].iter().filter(same).count();
        let hash = BuildHasherDefault::<DefaultHasher>::default().hash_one(key);
        self.reader.table(nth, hash)
    }

    pub(super) fn table(
        self: &Rc<Self>,
        at: usize,
        table: &parse::Table,
        laid: &table::Laid,
        area: Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let rolls = table.roll().and_then(Result::ok).zip(table.control);
        let rolls =
            rolls.map(|(rolls, control)| (rolls, control, self.roll_key(at, &rolls.marker.key)));
        let result = rolls
            .zip(self.doc.ctx.as_ref())
            .and_then(|((rolls, _, key), ctx)| roll_table::result_in(ctx, key, &rolls.marker.key));
        let recorder = self.recorder(at);
        let measure = self.prose_measure.filter(|_| {
            self.doc.mode != parse::Mode::Tile
                && self.doc.table_editor.is_none()
                && !laid.scrolls
                && laid.grid.is_none()
        });
        let rows = table::draw(
            (self, at),
            table,
            laid,
            result.as_ref().and_then(RollResult::row),
            recorder.as_ref().zip(self.source[at].as_ref()),
            (
                self.doc.table_editor.as_ref(),
                area,
                self.doc.spelling.is_some(),
            ),
            (window, cx),
        );
        v_flex()
            .w_full()
            .when_some(measure, |block, measure| {
                block.max_w(measure.max(laid.width))
            })
            .child(kit::target(div().child(rows), TABLE))
            .children(rolls.map(|rolls| self.roll_control(at, table, rolls, result, window, cx)))
            .children(
                table
                    .roll()
                    .and_then(Result::err)
                    .map(|error| warning(error)),
            )
            .child(kit::gap(S))
            .into_any_element()
    }

    fn roll_control(
        &self,
        at: usize,
        table: &parse::Table,
        (rolls, control, key): (&parse::Rolls, Control, TableKey),
        result: Option<RollResult>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let marker = &rolls.marker;
        let label = crate::design::reader::human_label(&marker.key);
        let ctx = self.doc.ctx.clone();
        let part = |name: &str| self.part(format!("{name}-{control}"));
        let ask = Rc::new({
            let (ctx, rolls) = (ctx.clone(), rolls.clone());
            move |typed: Option<i64>, window: &mut Window| {
                if let Some(ctx) = &ctx {
                    roll_table::ask_in(ctx, key, &rolls.marker, &rolls.rows, typed);
                    window.refresh();
                }
            }
        });
        let typed = ctx
            .as_ref()
            .map(|ctx| roll_table::typed_in(ctx, key))
            .unwrap_or_default();
        let focus = self.focus(at, control, window, cx);
        let button = {
            let ask = ask.clone();
            Button::secondary(part("roll"), format!("Roll {}", marker.dice))
                .track(&focus)
                .icon(icons::DICE)
                .on_click(move |_, window, _| ask(None, window))
        };
        let field = {
            let (changed, entered) = (ctx.clone(), ctx.clone());
            let (kept, name) = (self.kept.clone(), marker.key.clone());
            kit::TextField::new(part("typed"), typed.clone())
                .when(!typed.trim().is_empty(), |field| {
                    field.trailing(kit::secondary_text("Enter"))
                })
                // The row with the keyboard stays built.
                .on_focused(move |_, cx| kept.update(cx, |kept, _| kept.focused = Some(at)))
                .placeholder(YOUR_ROLL)
                .name(format!("{YOUR_ROLL} for {label}"))
                .width(XXL * 3.0)
                .on_change(move |words, _, _| {
                    if let Some(ctx) = &changed {
                        roll_table::set_typed_in(ctx, key, words.to_owned());
                    }
                })
                .on_enter(move |window, _| {
                    let Some(ctx) = &entered else { return };
                    let typed = roll_table::typed_in(ctx, key);
                    if let Some(value) = crate::design::parse_signed(&typed) {
                        roll_table::set_typed_in(ctx, key, String::new());
                        ask(Some(value), window);
                    } else if !typed.trim().is_empty() {
                        roll_table::typed_not_a_number_in(ctx, key, &name);
                        window.refresh();
                    }
                })
        };
        let on_table = self.doc.on_table.clone();
        let mark = on_table.clone().filter(|_| table.implied).map(|on_table| {
            let (words, marker) = (self.doc.source.clone(), marker.clone());
            Button::quiet(part("mark-table"), ADD_TO_ROLL_TABLES)
                .density(Density::Read)
                .name(format!("Add {label} to roll tables"))
                .hint(
                    "Adds a marker line above the table, so loot and journeys can roll it by name.",
                )
                .on_click(move |_, window, cx| {
                    let request = roll_table::mark_choice(&words, control, marker.clone());
                    on_table(TableAct::Mark(request), window, cx);
                })
        });
        let acts = result.as_ref().and_then(RollResult::matched).map(|roll| {
            let words = roll.words().to_owned();
            let owner = (control, words.clone());
            let copied = self
                .kept
                .read(cx)
                .copied_roll
                .as_ref()
                .and_then(Copied::owner)
                == Some(&owner);
            let kept = self.kept.clone();
            let copy = Button::quiet(part("copy-roll"), "Copy")
                .copied(copied)
                .density(Density::Read)
                .name(format!("Copy the roll on {label}"))
                .on_click(move |_, window, cx| {
                    let receipt = Copied::write(owner.clone(), words.clone(), window, cx);
                    kept.update(cx, |kept, _| kept.copied_roll = Some(receipt));
                });
            let roll = roll.clone();
            let log = on_table.map(|on_table| {
                Button::quiet(part("log-roll"), "Add to Log")
                    .density(Density::Read)
                    .name(format!("Add the roll on {label} to the Log"))
                    .on_click(move |_, window, cx| {
                        on_table(TableAct::Log(roll.clone()), window, cx);
                    })
            });
            flex_row().flex_none().gap(S).child(copy).children(log)
        });
        let result = result.map(|result| {
            let result = result.into_words();
            let words = format!("{ROLL_RESULT}: {result}");
            let line = kit::text::one_line(Type::Body, colors().text, result.clone())
                .id(part("roll-result"))
                .tooltip(kit::tooltip::tip(result.into()));
            let line = div()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .child(kit::target(line, words));
            kit::target(line, ROLL_RESULT)
        });
        // The controls after the first child keep their own pointer.
        let own = |row: gpui::Div| match self.presses.clone() {
            Some(presses) => row.on_children_prepainted(move |bounds, _, _| {
                bounds
                    .into_iter()
                    .skip(1)
                    .for_each(|bounds| presses.ignore(bounds));
            }),
            None => row,
        };
        let button = source::control(
            div().id(part("roll-place")).child(button),
            self.presses.as_ref(),
        );
        // The result has a line of its own from the start, so a roll moves nothing.
        let line = div()
            .mt(S)
            .h(Density::Read.control())
            .w_full()
            .flex()
            .items_center()
            .gap(S);
        v_flex()
            .pt(S)
            .child(
                own(wrapping_row().gap(S))
                    .child(button)
                    .child(field)
                    .children(mark),
            )
            .child(own(line.overflow_hidden()).children(result).children(acts))
            .children(marker.per.warning().map(|words| warning(&words)))
            .into_any_element()
    }
}
