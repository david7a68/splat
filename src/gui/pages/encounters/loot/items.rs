//! The quick field keeps its arrows and Enter. Add item also lets the DM browse,
//! filter by actual rarity, inspect a source, or add the typed description.
use super::*;
use splat_content_ui::lookup::card::Destination;

struct Suggestion {
    id: String,
    line: String,
    title: String,
    detail: String,
    table: bool,
}

/// A prepared item, table result or live reward uses the same source resolution.
/// Keep an explicit link even when its label also names another item.
pub(in crate::gui::pages) fn reward(id: ElementId, line: &str, cx: &mut Context<SplatRoot>) -> Div {
    let catalog = cx
        .try_global::<kit::markdown::Host>()
        .and_then(|host| loot_editor::catalogue(&host.0));
    linked_reward(id, line, catalog.as_deref(), false, cx)
}

/// Keep the selected source in view as Lookup changes the ledger layout.
pub(in crate::gui::pages::encounters) fn ledger_reward(
    id: ElementId,
    line: &str,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let catalog = cx
        .try_global::<kit::markdown::Host>()
        .and_then(|host| loot_editor::catalogue(&host.0));
    linked_reward(id, line, catalog.as_deref(), true, cx)
}

fn linked_reward(
    id: ElementId,
    line: &str,
    catalog: Option<&Catalogue>,
    ledger: bool,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let item = catalog.and_then(|catalog| catalog.item(line));
    let link = item.map_or(line, |item| &item.link);
    let target = loot_editor::single_target(link);
    let label = target
        .and_then(|_| loot_editor::shown(line))
        .unwrap_or(line)
        .to_owned();
    let label = if ledger {
        loot_editor::Reward::parse(line)
            .ledger_label()
            .unwrap_or(label)
    } else {
        label
    };
    let mut row = kit::h_flex().gap(S).flex_1().min_w_0();
    if let Some(target) = target
        && let Some(index) = kit::markdown::link_index_of(cx)
        && let to @ Destination::Object { .. } = index.note_link(target, None)
    {
        let source = item
            .filter(|item| item.source != splat_content_ui::library::BUILTIN_NAME)
            .map(|item| item.source.clone());
        row = row.child(
            div().min_w_0().child(
                kit::Link::object(id.clone(), label.clone(), Some(to.clone()))
                    .name(format!("Open {label} in Lookup"))
                    .wrap()
                    .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                        if ledger {
                            root.pages.encounters.loot_source =
                                Some((id.clone(), Default::default()));
                        }
                        root.app.lookup.open_destination(&to);
                    })),
            ),
        );
        if let Some(source) = source {
            row = row.child(kit::secondary_text(source).truncate());
        }
    } else {
        row = row.child(kit::body_text(label));
    }
    row
}

impl List {
    pub(super) fn reward(
        &self,
        id: &str,
        line: &str,
        catalog: &Catalogue,
        cx: &mut Context<SplatRoot>,
    ) -> Div {
        linked_reward(self.id(id), line, Some(catalog), false, cx)
    }

    fn suggestions(&self, state: &LootState, catalog: &Catalogue) -> (Vec<Suggestion>, usize) {
        let typed = state.add.trim();
        let browse = state.mode == Mode::Items;
        if !browse && typed.is_empty() {
            return (vec![], 0);
        }
        let found = state.search.find(catalog, state.mode, typed, &state.filter);
        let mut rows = Vec::new();
        if let Some(tables) = found.tables {
            let times = loot_editor::typed_times(typed);
            for i in 0..tables.len().min(loot_editor::MOST_TABLES) {
                let table = &catalog.sources.tables[tables.at(i).unwrap()];
                rows.push(Suggestion {
                    id: table.key.clone(),
                    table: true,
                    line: Loot::Roll {
                        times,
                        key: table.key.clone(),
                    }
                    .line(),
                    title: if times == 1 {
                        table.key.clone()
                    } else {
                        format!("{times} × {}", table.key)
                    },
                    detail: table
                        .fault()
                        .unwrap_or_else(|| format!("{} · {}", table.dice, table.path)),
                });
            }
        }
        let start = if browse {
            page_start(state.item_page, found.items.len(), self.page)
        } else {
            0
        };
        let page = if browse { self.page } else { QUICK_SUGGESTIONS };
        for &at in found.items.iter().skip(start).take(page) {
            let item = &catalog.sources.items[at];
            rows.push(Suggestion {
                id: item.link.clone(),
                table: false,
                line: item.link.clone(),
                title: item.name.clone(),
                detail: if browse {
                    item.detail
                        .strip_suffix(&format!(" · {}", item.source))
                        .unwrap_or(&item.detail)
                        .to_owned()
                } else {
                    item.detail.clone()
                },
            });
        }
        (rows, found.items.len())
    }

    fn submit(&self, picked: Option<String>, enter: bool) -> impl Fn(&mut SplatRoot) + 'static {
        let list = self.clone();
        move |root| {
            let catalog = loot_editor::catalogue(&root.ctx);
            let state = list.state(root);
            let Ok(n) = state.quantity().checked() else {
                return;
            };
            let choice = if enter {
                state.highlight.clone().or_else(|| picked.clone())
            } else {
                picked.clone()
            };
            if enter && state.mode == Mode::Items && choice.is_none() {
                state.reason = Some("Choose an item or use Add as text.".to_owned());
                return;
            }
            if let Some(line) = &choice
                && !catalog.is_some_and(|index| {
                    list.suggestions(state, &index)
                        .0
                        .iter()
                        .any(|row| &row.line == line)
                })
            {
                state.highlight = None;
                return;
            }
            list.change(root, |lines, state| {
                let typed = state.add.trim();
                if state.mode == Mode::Quick && choice.is_none() && loot_editor::too_many(typed) {
                    state.reason = Some(format!("One line rolls at most {MAX_ROLLS} times."));
                    return;
                }
                let mut line = choice.unwrap_or_else(|| typed.to_owned());
                if line.is_empty() {
                    return;
                }
                if n > 1 {
                    if matches!(Loot::parse(&line), Loot::Roll { .. }) {
                        state.reason = Some("Set quantity to 1 before adding a roll.".to_owned());
                        return;
                    }
                    line = loot_editor::Reward::new(&line).line(n);
                }
                if list.add(lines, state, vec![line], None) {
                    state.clear_item();
                }
            })
        }
    }

    fn rarity(
        &self,
        state: &LootState,
        catalog: &Catalogue,
        cx: &mut Context<SplatRoot>,
    ) -> impl IntoElement {
        let count = state.filter.count();
        let label = if count == 0 {
            "Rarity".into()
        } else {
            format!("Rarity ({count})")
        };
        let mut menu = kit::MenuButton::new(
            self.id("rarity"),
            kit::Button::quiet(self.id("rarity-open"), label)
                .name("Filter loot by rarity")
                .icon_after(icons::DOWN)
                .selected(count > 0),
        );
        if count > 0 {
            menu = menu.item(kit::MenuItem::new("Clear rarity").on_click(kit::clicked(
                cx,
                self.update(|s| {
                    s.filter = Filter::default();
                    s.item_page = 0;
                    s.highlight = None;
                }),
            )));
        }
        if let Some(options) = catalog.choices.get(&Facet::Rarity) {
            for (rarity, n) in options {
                let value = rarity.clone();
                menu = menu.item(
                    kit::MenuItem::new(format!("{rarity} ({n})"))
                        .checked(state.filter.is_chosen(Facet::Rarity, rarity))
                        .on_click(kit::clicked(
                            cx,
                            self.update(move |s| {
                                s.filter.toggle(Facet::Rarity, &value);
                                s.item_page = 0;
                                s.highlight = None;
                            }),
                        )),
                );
            }
        } else {
            menu = menu.item(
                kit::MenuItem::new("No items have a rarity.")
                    .blocked(Some("No items have a rarity.")),
            );
        }
        menu
    }

    pub(super) fn items(
        &self,
        name: &str,
        state: &LootState,
        catalog: Option<&Catalogue>,
        beside: bool,
        cx: &mut Context<SplatRoot>,
    ) -> (Div, Option<Div>) {
        let (quantity, rejected) = state.quantity().field();
        let blocked = state.quantity().checked().err();
        let browse = state.mode == Mode::Items;
        let (rows, total) = catalog.map_or_else(Default::default, |c| self.suggestions(state, c));
        let first = rows.first().filter(|_| browse).map(|row| row.line.clone());
        let highlighted = state.highlight.as_ref().or(first.as_ref());
        let list = self.clone();
        let field = kit::TextField::new(self.id("add"), state.add.clone())
            .name(format!("Add loot to {name}"))
            .search()
            .clearable(self.id("clear-description"), "Clear item")
            .placeholder(super::ITEM_PROMPT)
            .on_change(kit::on_edit(cx, move |root, words: &str| {
                let s = list.state(root);
                s.add = words.to_owned();
                s.highlight = None;
                s.reason = None;
                s.item_page = 0;
            }))
            .on_enter(kit::on_act(cx, self.submit(first.clone(), true)))
            .on_escape(kit::on_act(
                cx,
                self.update(|s| {
                    if s.highlight.take().is_none() {
                        s.add.clear();
                        s.item_page = 0;
                        s.reason = None;
                    }
                }),
            ));
        let lines: Vec<_> = rows.iter().map(|row| row.line.clone()).collect();
        let list = self.clone();
        let field = field.list_keys(cx.listener(move |root, event: &gpui::KeyDownEvent, _, cx| {
            if event.keystroke.modifiers.modified() || lines.is_empty() {
                return;
            }
            let state = list.state(root);
            let at = state
                .highlight
                .as_ref()
                .and_then(|line| lines.iter().position(|l| l == line))
                .or(browse.then_some(0));
            let next = match event.keystroke.key.as_str() {
                "down" => Some(at.map_or(0, |i| (i + 1).min(lines.len() - 1))),
                "up" => at.and_then(|i| i.checked_sub(1)),
                // Release the explicit choice before the search field clears its words.
                "escape" if state.highlight.is_some() => None,
                _ => return,
            };
            state.highlight = next.map(|i| lines[i].clone());
            state.reveal_item.set(true);
            cx.stop_propagation();
            cx.notify();
        }));
        let field = div().flex_1().min_w_0().child(field);
        let mut block = kit::v_flex().gap(XS);
        let mut input = kit::h_flex().gap(S).child(field);
        if browse && let Some(catalog) = catalog {
            input = input.child(self.rarity(state, catalog, cx));
        }
        block = block.child(input);
        if browse || state.quantity.is_some() {
            let list = self.clone();
            let mut actions = kit::wrapping_row()
                .gap(S)
                .child(kit::secondary_text("Quantity"))
                .child(
                    kit::Stepper::new(
                        self.id("quantity"),
                        "loot quantity",
                        i64::from(quantity),
                        1..=i64::from(loot_editor::MAX_QTY),
                    )
                    .well(XXL + L + S)
                    .review(
                        rejected,
                        kit::on_edit(cx, move |root, edit| {
                            let state = list.state(root);
                            state.quantity = Some(state.quantity().edited(edit));
                        }),
                    ),
                )
                .child(
                    kit::Button::quiet(self.id("manual"), "Add as text")
                        .blocked(blocked.or_else(|| {
                            state
                                .add
                                .trim()
                                .is_empty()
                                .then_some("Type a description first.")
                        }))
                        .on_click(kit::clicked(cx, self.submit(None, false))),
                );
            if state.quantity.is_some() && state.add.is_empty() {
                actions = actions.child(
                    kit::Button::quiet(self.id("clear-item"), "Clear")
                        .name("Clear item")
                        .on_click(kit::clicked(cx, self.update(LootState::clear_item))),
                );
            }
            block = block.child(actions);
            if browse && rows.is_empty() {
                block = block.child(kit::help(crate::design::no_matches!(
                    "items",
                    "Choose Add as text to use your description."
                )));
            }
        }
        let mut pager = if browse {
            self.pages(
                "items",
                page_start(state.item_page, total, self.page),
                total,
                |s, p| {
                    s.item_page = p;
                    s.highlight = None;
                    s.reveal_item.set(true);
                },
                cx,
            )
        } else {
            None
        };
        // The separate pane has a fixed footer. Inline, keep the arrows
        // after the search controls and before any title that can wrap.
        if !beside {
            block = block.children(pager.take());
        }
        let mut previous = None;
        for row in rows {
            let kind = if row.table { "table" } else { "item" };
            if previous != Some(kind) {
                previous = Some(kind);
                block = block.child(kit::text::group_label(
                    if row.table { "Roll tables" } else { "Items" },
                    if browse { total } else { 0 },
                ));
            }
            let selected = highlighted == Some(&row.line);
            let id = ElementId::Name(format!("loot-suggest-{kind}:{}:{}", self.key, row.id).into());
            if browse && let Some(catalog) = catalog {
                block = block.child(
                    kit::h_flex()
                        .gap(S)
                        .children(
                            (selected && state.reveal_item.take())
                                .then(|| kit::reveal::reveal(kit::reveal::Align::Least)),
                        )
                        .child(
                            kit::v_flex()
                                .min_w_0()
                                .flex_1()
                                .child(self.reward(
                                    &format!("read:{}", row.id),
                                    &row.line,
                                    catalog,
                                    cx,
                                ))
                                .child(kit::secondary_text(row.detail).truncate()),
                        )
                        .child(
                            kit::Button::row_add(id)
                                .name(format!("Add {} to loot", row.title))
                                .blocked(blocked)
                                .selected(selected)
                                .on_click(kit::clicked(cx, self.submit(Some(row.line), false))),
                        ),
                );
            } else {
                block = block.child(
                    kit::Row::new(id, row.title.clone())
                        .height(Density::Read.control())
                        .grows()
                        .listed(kit::Listed::by_hand())
                        .selected(selected)
                        .children(
                            (selected && state.reveal_item.take())
                                .then(|| kit::reveal::reveal(kit::reveal::Align::Least)),
                        )
                        .child(kit::body_text(row.title).truncate())
                        .child(kit::secondary_text(row.detail).truncate())
                        .on_click(kit::clicked(cx, self.submit(Some(row.line), false))),
                );
            }
        }
        (block, pager)
    }
}
