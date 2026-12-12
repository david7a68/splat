//! Choosing a marked campaign table and trying it without editing the draft.
use super::*;
use splat_campaign::roll_table::Table;

#[derive(Clone)]
struct Selection {
    table: Arc<Table>,
    count: u32,
    results: Vec<(i64, String)>,
    page: usize,
}

#[derive(Clone, Default)]
pub(super) struct Tables {
    word: String,
    page: usize,
    selected: Option<Selection>,
    // An existing deferred roll is replaced only when the DM accepts the preview
    // or saves a different roll. Other edits to the list cancel this target.
    pub replace: Option<(usize, String)>,
}

impl Selection {
    // Check on a press, never scan a table's rows in a frame.
    fn validate(&self, ctx: &crate::state_context::StateContext) -> Result<(), String> {
        if loot_editor::catalogue(ctx)
            .as_ref()
            .and_then(|c| c.table(&self.table.key))
            == Some(&*self.table)
        {
            Ok(())
        } else {
            Err("The table changed. Choose it again.".into())
        }
    }
}

impl Tables {
    fn select(&mut self, table: &Table, count: u32) {
        self.selected = Some(Selection {
            table: Arc::new(table.clone()),
            count,
            results: Vec::new(),
            page: 0,
        });
    }

    fn roll(
        &mut self,
        ctx: &crate::state_context::StateContext,
        at: Option<usize>,
    ) -> Result<(), String> {
        if let Some(sel) = &mut self.selected {
            sel.validate(ctx)?;
            if let Some(at) = at {
                if let Some(row) = sel.results.get_mut(at) {
                    *row = loot_editor::draw(ctx, &sel.table, 1)?.remove(0);
                }
            } else {
                sel.results = loot_editor::draw(ctx, &sel.table, sel.count)?;
            }
        }
        Ok(())
    }
}

impl List {
    pub(super) fn open_roll(&self, at: usize, now: bool) -> impl Fn(&mut SplatRoot) + 'static {
        let list = self.clone();
        move |root| {
            let catalog = loot_editor::catalogue(&root.ctx);
            let ctx = root.ctx.clone();
            list.change(root, |lines, state| {
                let Some(line) = lines.get(at) else { return };
                let Loot::Roll { times, key } = Loot::parse(line) else {
                    return;
                };
                state.mode = Mode::Tables;
                state.tables = Tables {
                    replace: Some((at, line.clone())),
                    ..Default::default()
                };
                if let Some(table) = catalog.as_ref().and_then(|index| index.table(&key)) {
                    state.tables.select(table, times);
                    if now {
                        state.reason = state.tables.roll(&ctx, None).err();
                    }
                }
            });
        }
    }

    fn draw(&self, at: Option<usize>) -> impl Fn(&mut SplatRoot) + 'static {
        let key = self.key.clone();
        move |root| {
            let state = root.pages.encounters.loot.entry(key.clone()).or_default();
            state.reason = state.tables.roll(&root.ctx, at).err();
        }
    }

    fn accept(&self, later: bool) -> impl Fn(&mut SplatRoot) + 'static {
        let list = self.clone();
        move |root| {
            let ctx = root.ctx.clone();
            list.change(root, |lines, state| {
                let Some(sel) = &state.tables.selected else {
                    return;
                };
                if let Err(reason) = sel.validate(&ctx) {
                    state.reason = Some(reason);
                    return;
                }
                let rewards = if later {
                    vec![
                        Loot::Roll {
                            times: sel.count,
                            key: sel.table.key.clone(),
                        }
                        .line(),
                    ]
                } else {
                    let mut rewards = Vec::new();
                    for (_, line) in &sel.results {
                        if line.trim().is_empty() || matches!(Loot::parse(line), Loot::Roll { .. })
                        {
                            state.reason = Some(
                                "A result is empty or names another roll. Add it by hand.".into(),
                            );
                            return;
                        }
                        rewards.push(line.clone());
                    }
                    rewards
                };
                let replace = state.tables.replace.as_ref().map(|(i, _)| *i);
                if list.add(lines, state, rewards, replace) {
                    state.tables.replace = None;
                    if let Some(sel) = &mut state.tables.selected {
                        sel.results.clear();
                    }
                }
            });
        }
    }

    fn pick(
        &self,
        tables: &Tables,
        catalog: &Catalogue,
        root: &SplatRoot,
        cx: &mut Context<SplatRoot>,
    ) -> Div {
        let mut panel = kit::v_flex().gap(XS);
        let found = catalog.search(
            &root.ctx,
            &format!("tables:{}", self.key),
            &tables.word,
            &Filter::default(),
        );
        let key = self.key.clone();
        panel = panel.child(
            kit::TextField::new(self.id("find-table"), tables.word.clone())
                .name("Find a roll table")
                .placeholder("Find a roll table")
                .on_change(kit::on_edit(cx, move |root: &mut SplatRoot, word: &str| {
                    let state = root.pages.encounters.loot.entry(key.clone()).or_default();
                    state.tables.word = word.to_owned();
                    state.tables.page = 0;
                    state.tables.selected = None;
                    state.reason = None;
                })),
        );
        if found.tables.is_empty() {
            return panel.child(kit::help("No tables match."));
        }
        let start = page_start(tables.page, found.tables.len());
        for row in start..(start + PAGE).min(found.tables.len()) {
            let table = &catalog.sources.tables[found.tables.at(row).unwrap()];
            let key = table.key.clone();
            let list = self.clone();
            panel = panel.child(
                kit::Button::quiet(
                    self.id(&format!("choice:{key}")),
                    format!("{key} · {} · {}", table.dice, table.path),
                )
                .name(format!("Choose {key}"))
                .line_start()
                .density(Density::Read)
                .fit()
                .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                    if let Some(index) = loot_editor::catalogue(&root.ctx)
                        && let Some(table) = index.table(&key)
                    {
                        let state = list.state(root);
                        let times = state.tables.replace.as_ref().map_or_else(
                            || loot_editor::typed_times(&state.tables.word),
                            |(_, line)| loot_editor::typed_times(line),
                        );
                        state.tables.select(table, times);
                        state.reason = None;
                    }
                })),
            );
        }
        panel.child(self.pages(
            "tables",
            start,
            found.tables.len(),
            |s, p| s.tables.page = p,
            cx,
        ))
    }

    pub(super) fn tables(
        &self,
        state: &LootState,
        catalog: &Catalogue,
        root: &SplatRoot,
        cx: &mut Context<SplatRoot>,
    ) -> Div {
        let tables = &state.tables;
        let mut panel = kit::v_flex().gap(XS);
        if catalog.sources.tables.is_empty() {
            return panel.child(kit::help(loot_editor::NO_TABLES));
        }
        let Some(sel) = &tables.selected else {
            return self.pick(tables, catalog, root, cx);
        };
        let table = &sel.table;
        panel = panel
            .child(
                kit::Button::secondary(
                    self.id("change-table"),
                    format!("{} · {}", table.key, table.dice),
                )
                .name("Choose a different roll table")
                .icon_after(icons::DOWN)
                .fit()
                .on_click(kit::clicked(
                    cx,
                    self.update(|s| {
                        s.tables.selected = None;
                        s.tables.word.clear();
                        s.tables.page = 0;
                        s.reason = None;
                    }),
                )),
            )
            .child(kit::secondary_text(table.path.clone()));
        if let Some(problem) = table.fault() {
            return panel.child(reason(problem));
        }
        if !catalog
            .table(&table.key)
            .is_some_and(|t| t.path == table.path && t.dice == table.dice)
        {
            return panel.child(reason("The table changed. Choose it again."));
        }
        let list = self.clone();
        let times = kit::Stepper::new(
            self.id("times"),
            "loot rolls",
            i64::from(sel.count),
            1..=i64::from(MAX_ROLLS),
        )
        .on_change(kit::on_edit(
            cx,
            move |root: &mut SplatRoot, value: &i64| {
                let ctx = root.ctx.clone();
                let state = list.state(root);
                if let Some(sel) = &mut state.tables.selected {
                    sel.count = *value as u32;
                    if !sel.results.is_empty() {
                        let count = sel.count as usize;
                        sel.results.truncate(count);
                        if sel.results.len() < count {
                            let more = count - sel.results.len();
                            match sel
                                .validate(&ctx)
                                .and_then(|()| loot_editor::draw(&ctx, &sel.table, more as u32))
                            {
                                Ok(results) => sel.results.extend(results),
                                Err(reason) => {
                                    sel.results.clear();
                                    state.reason = Some(reason);
                                }
                            }
                        }
                    }
                }
            },
        ));
        let roll = if sel.results.is_empty() {
            "Roll now"
        } else {
            "Reroll all"
        };
        panel = panel.child(
            kit::wrapping_row()
                .gap(S)
                .child(kit::secondary_text("Rolls"))
                .child(times)
                .child(
                    kit::Button::secondary(self.id("roll"), roll)
                        .icon(icons::DICE)
                        .on_click(kit::clicked(cx, self.draw(None))),
                )
                .child(
                    kit::Button::quiet(
                        self.id("later"),
                        if tables.replace.is_some() {
                            "Update roll"
                        } else {
                            "Save rolls for play"
                        },
                    )
                    .on_click(kit::clicked(cx, self.accept(true))),
                ),
        );
        if !sel.results.is_empty() {
            panel = panel
                .child(kit::rule())
                .child(kit::label("Results", sel.results.len()));
            for (at, (value, line)) in sel.results.iter().enumerate() {
                panel = panel.child(
                    kit::h_flex()
                        .gap(S)
                        .child(kit::secondary_text(value.to_string()).w(XXL + L))
                        .child(self.reward(&format!("preview:{at}"), line, catalog, cx))
                        .child(
                            kit::IconButton::new(
                                self.id(&format!("reroll:{at}")),
                                icons::REFRESH,
                                format!("Reroll result {}", at + 1),
                            )
                            .on_click(kit::clicked(cx, self.draw(Some(at)))),
                        ),
                );
            }
            panel = panel.child(
                kit::h_flex()
                    .gap(S)
                    .child(
                        kit::Button::secondary(
                            self.id("accept"),
                            if tables.replace.is_some() {
                                "Replace roll"
                            } else {
                                "Add to loot"
                            },
                        )
                        .on_click(kit::clicked(cx, self.accept(false))),
                    )
                    .child(
                        kit::Button::quiet(self.id("clear"), "Clear").on_click(kit::clicked(
                            cx,
                            self.update(|state| {
                                if let Some(sel) = &mut state.tables.selected {
                                    sel.results.clear()
                                }
                            }),
                        )),
                    ),
            );
        }
        let start = page_start(sel.page, table.rows.len());
        panel = panel
            .child(kit::rule())
            .child(kit::label("Table", table.rows.len()));
        for (i, row) in table.rows.iter().enumerate().skip(start).take(PAGE) {
            let span = if row.min == row.max {
                row.min.to_string()
            } else {
                format!("{}–{}", row.min, row.max)
            };
            panel = panel.child(
                kit::h_flex()
                    .gap(S)
                    .child(kit::secondary_text(span).w(XXL + L))
                    .child(self.reward(
                        &format!("outcome:{i}"),
                        table.markup.get(i).unwrap_or(&row.text),
                        catalog,
                        cx,
                    )),
            );
        }
        panel.child(self.pages(
            "outcomes",
            start,
            table.rows.len(),
            |s, p| {
                if let Some(sel) = &mut s.tables.selected {
                    sel.page = p
                }
            },
            cx,
        ))
    }
}
