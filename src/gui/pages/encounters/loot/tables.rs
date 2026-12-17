//! Choosing a marked campaign table and trying it without editing the draft.
use super::*;
use splat_campaign::roll_table::Table;

#[derive(serde::Serialize, serde::Deserialize)]
struct Selection {
    table: Table,
    count: Count,
    /// Some while choosing a table or previewing results. After Add, the
    /// table is still handy for another roll, but nothing needs recovery.
    preview: Option<Vec<(i64, String)>>,
    page: usize,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Tables {
    #[serde(skip)]
    word: String,
    #[serde(skip)]
    page: usize,
    #[serde(skip)]
    browsing: bool,
    selected: Option<Selection>,
    // An existing deferred roll is replaced only when the DM accepts the preview
    // or saves a different roll. A change to this row cancels the target.
    pub replace: Option<(usize, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewed: Option<Vec<String>>,
}

impl Selection {
    fn results(&self) -> &[(i64, String)] {
        // The first digit of 12 can hide the second result, never throw it away.
        // Only the visible prefix is accepted. Rejected input keeps the full preview.
        let rows = self.preview.as_deref().unwrap_or_default();
        match self.count.checked() {
            Ok(n) => &rows[..rows.len().min(n as usize)],
            Err(_) => rows,
        }
    }

    fn revise(
        &mut self,
        ctx: &crate::state_context::StateContext,
        edit: &Result<i64, String>,
    ) -> Result<(), String> {
        self.count = self.count.edited(edit);
        let rolled = self.preview.get_or_insert_default().len() as u32;
        if let Ok(n) = self.count.checked()
            && rolled > 0
            && n > rolled
        {
            self.validate(ctx)?;
            let more = loot_editor::draw(ctx, &self.table, n - rolled)?;
            self.preview.get_or_insert_default().extend(more);
        }
        Ok(())
    }

    // A table change can prevent a draw. Never add a partial preview.
    fn accept_count(&self, later: bool) -> Result<u32, &'static str> {
        let count = self.count.checked()?;
        if !later && self.results().len() != count as usize {
            return Err("Enter the count again to finish rolling.");
        }
        Ok(count)
    }

    // Check on a press, never scan a table's rows in a frame.
    fn validate(&self, ctx: &crate::state_context::StateContext) -> Result<(), String> {
        if loot_editor::catalogue(ctx)
            .as_ref()
            .and_then(|c| c.table(&self.table.key))
            == Some(&self.table)
        {
            Ok(())
        } else {
            Err("The table changed. Choose it again.".into())
        }
    }
}

impl Tables {
    pub(super) fn stop_browsing(&mut self) {
        self.browsing = false;
    }

    pub(super) fn idle(&self) -> bool {
        self.replace.is_none() && self.selected.as_ref().is_none_or(|s| s.preview.is_none())
    }

    pub(super) fn target(&self, lines: &[String]) -> Option<usize> {
        let (at, line) = self.replace.as_ref()?;
        (lines.get(*at) == Some(line)).then_some(*at)
    }

    pub(super) fn finish(&mut self) {
        self.browsing = false;
        self.reviewed = None;
        self.replace = None;
        if let Some(sel) = &mut self.selected {
            sel.preview = None;
            sel.count = Count::Valid(sel.count.field().0);
        }
    }

    fn select(&mut self, table: &Table, count: u32) {
        self.browsing = false;
        self.selected = Some(Selection {
            table: table.clone(),
            count: Count::Valid(count),
            preview: Some(Vec::new()),
            page: 0,
        });
    }

    fn roll(
        &mut self,
        ctx: &crate::state_context::StateContext,
        at: Option<usize>,
    ) -> Result<(), String> {
        if let Some(sel) = &mut self.selected {
            let count = sel.count.checked()?;
            sel.validate(ctx)?;
            if let Some(at) = at {
                if let Some(row) = sel.preview.as_mut().and_then(|rows| rows.get_mut(at)) {
                    *row = loot_editor::draw(ctx, &sel.table, 1)?.remove(0);
                }
            } else {
                sel.preview = Some(loot_editor::draw(ctx, &sel.table, count)?);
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
        let list = self.clone();
        move |root| {
            let ctx = root.ctx.clone();
            let state = list.state(root);
            state.reason = state.tables.roll(&ctx, at).err();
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
                let Ok(count) = sel.accept_count(later) else {
                    return;
                };
                if let Err(reason) = sel.validate(&ctx) {
                    state.reason = Some(reason);
                    return;
                }
                let rewards = if later {
                    vec![
                        Loot::Roll {
                            times: count,
                            key: sel.table.key.clone(),
                        }
                        .line(),
                    ]
                } else {
                    let mut rewards = Vec::new();
                    for (_, line) in sel.results() {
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
                    state.tables.finish();
                }
            });
        }
    }

    fn choose_table(&self, root: &mut SplatRoot, key: &str) {
        if let Some(index) = loot_editor::catalogue(&root.ctx)
            && let Some(table) = index.table(key)
        {
            let state = self.state(root);
            if state
                .tables
                .selected
                .as_ref()
                .is_some_and(|sel| sel.preview.is_some() && sel.table == *table)
            {
                state.tables.stop_browsing();
            } else {
                let times = state
                    .tables
                    .replace
                    .as_ref()
                    .map_or(1, |(_, line)| loot_editor::typed_times(line));
                state.tables.select(table, times);
            }
            state.reason = None;
        }
    }

    fn pick(
        &self,
        root: &SplatRoot,
        state: &LootState,
        catalog: &Catalogue,
        cx: &mut Context<SplatRoot>,
    ) -> Div {
        let mut panel = kit::v_flex().gap(XS);
        let tables = &state.tables;
        let found = state
            .search
            .find(catalog, Mode::Tables, &tables.word, &state.filter)
            .tables
            .expect("table search");
        let list = self.clone();
        let input = kit::TextField::new(self.id("find-table"), tables.word.clone())
            .search()
            .name("Find a roll table")
            .placeholder("Find a roll table…")
            .clearable(self.id("clear-table"), "Clear table search")
            .on_escape(kit::on_act(
                cx,
                self.update(|s| {
                    if s.tables.word.is_empty() {
                        s.tables.stop_browsing();
                    } else {
                        s.tables.word.clear();
                        s.tables.page = 0;
                    }
                }),
            ))
            .on_change(kit::on_edit(cx, move |root: &mut SplatRoot, word: &str| {
                let state = list.state(root);
                state.tables.word = word.to_owned();
                state.tables.page = 0;
                state.reason = None;
            }));
        let start = page_start(tables.page, found.len(), self.page);
        let keys: Vec<_> = (start..(start + self.page).min(found.len()))
            .map(|i| catalog.sources.tables[found.at(i).unwrap()].key.clone())
            .collect();
        let owner = self.id(&format!("table-choice:{start}:{}", tables.word));
        let active = super::super::common::active_choice(root, &owner, keys.len());
        let list = self.clone();
        panel = panel.child(super::super::common::picker_keys(
            input,
            owner,
            keys.len(),
            move |root, i| list.choose_table(root, &keys[i]),
            cx,
        ));
        if found.is_empty() {
            return panel.child(kit::help(crate::design::no_matches("tables")));
        }
        panel =
            panel.children(self.pages("tables", start, found.len(), |s, p| s.tables.page = p, cx));
        for row in start..(start + self.page).min(found.len()) {
            let table = &catalog.sources.tables[found.at(row).unwrap()];
            let key = table.key.clone();
            let list = self.clone();
            let selected = active == row - start;
            panel = panel.child(kit::reveal::revealed(
                kit::button::line([kit::Button::quiet(
                    self.id(&format!("choice:{key}")),
                    format!("{key} · {} · {}", table.dice, table.path),
                )
                .name(format!("Choose {key}"))
                .density(Density::Read)
                .fit()
                .selected(selected)
                .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                    list.choose_table(root, &key)
                }))]),
                (selected && root.pages.encounters.reveal_choice.take())
                    .then_some(kit::reveal::Align::Least),
            ));
        }
        panel
    }

    pub(super) fn tables(
        &self,
        root: &SplatRoot,
        state: &LootState,
        catalog: &Catalogue,
        cx: &mut Context<SplatRoot>,
    ) -> Div {
        let tables = &state.tables;
        let mut panel = kit::v_flex().gap(XS);
        let clear = (!tables.idle()).then(|| {
            kit::Button::quiet(self.id("clear"), "Clear roll").on_click(kit::clicked(
                cx,
                self.update(|state| {
                    state.tables.finish();
                    state.reason = None;
                }),
            ))
        });
        let Some(sel) = &tables.selected else {
            let panel = panel.children(clear.map(|button| kit::button::line([button])));
            if catalog.sources.tables.is_empty() {
                return panel.child(kit::help(loot_editor::NO_TABLES));
            }
            return panel.child(self.pick(root, state, catalog, cx));
        };
        if tables.browsing {
            return panel
                .child(kit::button::line(
                    std::iter::once(
                        kit::Button::quiet(self.id("cancel-table"), "Cancel")
                            .on_click(kit::clicked(cx, self.update(|s| s.tables.browsing = false))),
                    )
                    .chain(clear),
                ))
                .child(self.pick(root, state, catalog, cx));
        }
        let table = &sel.table;
        let choose = kit::Button::secondary(
            self.id("change-table"),
            format!("{} · {}", table.key, table.dice),
        )
        .name("Choose a different roll table")
        .icon_after(icons::DOWN)
        .fit()
        .on_click(kit::clicked(
            cx,
            self.update(|s| {
                s.tables.browsing = true;
                s.tables.word.clear();
                s.tables.page = 0;
                s.reason = None;
            }),
        ));
        panel = panel
            .child(kit::h_flex().gap(S).child(choose).children(clear))
            .child(kit::secondary_text(table.path.clone()));
        if let Some(problem) = table.fault() {
            return panel.child(reason(problem));
        }
        if !catalog
            .table(&table.key)
            .is_some_and(|t| t.path == table.path && t.dice == table.dice)
        {
            return panel
                .child(reason("The table changed. Choose it again."))
                .children(
                    sel.results()
                        .iter()
                        .map(|(_, line)| kit::body_text(line.clone())),
                );
        }
        let list = self.clone();
        let (count, rejected) = sel.count.field();
        let blocked = sel.count.checked().err();
        let times = kit::Stepper::new(
            self.id("times"),
            "loot rolls",
            i64::from(count),
            1..=i64::from(MAX_ROLLS),
        )
        .review(
            rejected,
            kit::on_edit(cx, move |root: &mut SplatRoot, edit| {
                let ctx = root.ctx.clone();
                let state = list.state(root);
                if let Some(sel) = &mut state.tables.selected {
                    state.reason = sel.revise(&ctx, edit).err();
                }
            }),
        );
        let results = sel.results();
        let roll = if results.is_empty() {
            "Roll now"
        } else {
            "Reroll all"
        };
        panel = panel.child(
            kit::wrapping_row()
                .gap(S)
                .child(kit::secondary_text("Rolls"))
                .child(times)
                .child(kit::button::inline_line([
                    kit::Button::secondary(self.id("roll"), roll)
                        .icon(icons::DICE)
                        .blocked(blocked)
                        .on_click(kit::clicked(cx, self.draw(None))),
                    kit::Button::quiet(
                        self.id("later"),
                        if tables.replace.is_some() {
                            "Update roll"
                        } else {
                            "Save rolls for play"
                        },
                    )
                    .blocked(blocked)
                    .on_click(kit::clicked(cx, self.accept(true))),
                ])),
        );
        if !results.is_empty() {
            panel = panel
                .child(kit::rule())
                .child(kit::text::group_label("Results", results.len()));
            for (at, (value, line)) in results.iter().enumerate() {
                panel = panel.child(
                    kit::h_flex()
                        .gap(S)
                        .child(kit::secondary_text(value.to_string()).w(XXL + L))
                        .child(self.reward(&format!("preview:{at}"), line, catalog, cx))
                        .child(
                            kit::IconButton::new(
                                self.id(&format!("reroll:{at}")),
                                icons::DICE,
                                format!("Reroll result {}", at + 1),
                            )
                            .blocked(blocked)
                            .on_click(kit::clicked(cx, self.draw(Some(at)))),
                        ),
                );
            }
            panel = panel.child(
                kit::h_flex().gap(S).child(
                    kit::Button::secondary(
                        self.id("accept"),
                        if tables.replace.is_some() {
                            "Replace roll"
                        } else {
                            "Add to loot"
                        },
                    )
                    .blocked(sel.accept_count(false).err())
                    .on_click(kit::clicked(cx, self.accept(false))),
                ),
            );
        }
        let start = page_start(sel.page, table.rows.len(), self.page);
        panel = panel
            .child(kit::rule())
            .child(kit::text::group_label("Table", table.rows.len()));
        panel = panel.children(self.pages(
            "outcomes",
            start,
            table.rows.len(),
            |s, p| {
                if let Some(sel) = &mut s.tables.selected {
                    sel.page = p
                }
            },
            cx,
        ));
        for (i, row) in table.rows.iter().enumerate().skip(start).take(self.page) {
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
        panel
    }
}
