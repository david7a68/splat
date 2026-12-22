use crate::CombatFolder;
use crate::gui::kit::{self, Button, HeadingNote, HeadingRow, Link, Pane, TextField, ValueBlock};
use crate::gui::pages::encounters::settings as forms;
use crate::gui::pages::settings::{self, campaign_list};
use crate::gui::theme::{Density, L, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window};

fn scope() -> kit::UndoScope {
    kit::UndoScope::new("campaign-link")
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let lock = crate::campaigns::Campaigns::link_lock(root.app.blocked_campaign_edit());
    let Some(campaign) = root.app.campaigns.active_campaign() else {
        return kit::text(
            Type::Body,
            c.muted,
            "Select a campaign, or add one in Settings.",
        )
        .into_any_element();
    };
    let identity = if root.app.campaigns.editing_active() {
        ValueBlock::new(HeadingRow::new("Details"), true)
            .field(campaign_list::details_form(root, cx))
            .end()
    } else {
        let edited = campaign.clone();
        let heading = HeadingRow::new("Campaign folder")
            .note(HeadingNote::Status(campaign_list::folder_status(
                &campaign.path,
            )))
            .action(
                Button::quiet(
                    "link-edit-details",
                    root.app.campaigns.details_action(campaign.id),
                )
                .opens_form()
                .blocked(lock)
                .on_click(kit::clicked(cx, move |r| {
                    r.app.campaigns.start_edit(&edited, true)
                })),
            );
        ValueBlock::new(heading, true)
            .field(
                kit::v_flex()
                    .gap(XS)
                    .child(kit::text(Type::Heading, c.text, campaign.name.clone()))
                    .child(kit::body_text(campaign.path.display().to_string())),
            )
            .end()
    };
    let open = root.pages.campaigns.details_open;
    let mut details = kit::QuietSection::new("link-technical", "Technical details")
        .open(open)
        .on_toggle(kit::on_edit(cx, |root, open: &bool| {
            root.pages.campaigns.details_open = *open;
        }));
    if open {
        details = details
            .child(kit::body_text(format!("ID: {}", campaign.id)))
            .child(kit::help("Settings are stored in the campaign manifest."));
    }
    let overview = kit::v_flex()
        .child(identity)
        .child(dndbeyond(
            root,
            campaign.dndbeyond_campaign_id.as_deref(),
            lock,
            cx,
        ))
        .child(kit::gap(S))
        .child(folder(root, &campaign, None, cx));
    root.app
        .encounters
        .run_settings_prepare(&root.ctx, &root.app.campaigns);
    let mut folders = kit::v_flex();
    for kind in CombatFolder::ALL {
        folders = folders.child(folder(root, &campaign, Some(kind), cx));
    }
    let groups = kit::FormLayout::new(root.page_width(window, cx)).groups(overview, folders);
    let scope = scope();
    Pane::form("campaign-link", &scope)
        .children(campaign_list::blocked_reason(lock))
        .child(groups)
        .child(kit::gap(S))
        .child(details)
        .child(kit::gap(L))
        .messages(settings::footer(root, &scope, false, cx))
        .into_any_element()
}

fn folder(
    root: &mut SplatRoot,
    active: &crate::persistence::Campaign,
    kind: Option<CombatFolder>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    use crate::SettingsForm;
    let form = kind.map_or(SettingsForm::SessionFolder, SettingsForm::CombatFolder);
    let title = kind.map_or("Session folder", |k| k.label());
    let block = ValueBlock::new(
        HeadingRow::new(title),
        kind.is_none() || kind == Some(CombatFolder::Runs),
    );
    let lock = crate::campaigns::Campaigns::link_lock(root.app.blocked_campaign_edit());
    let crate::Splat {
        encounters,
        sessions,
        timeline,
        ..
    } = &mut root.app;
    let (row, text, disabled, focus, messages) = if let Some(k) = kind {
        let Some(row) = encounters.folder_row(k, active) else {
            return block
                .field(kit::status(&kit::Status::new(
                    icons::BUSY,
                    "Loading…",
                    colors().connection.busy,
                )))
                .end()
                .into_any_element();
        };
        let results = match k {
            CombatFolder::Runs => "run_folder-results",
            CombatFolder::Encounters => "encounter_folder-results",
            CombatFolder::Groups => "group_folder-results",
        };
        let mut lines = forms::notes(form.id(), encounters.folder_notes(k, active), cx);
        let acts = encounters.settings_results(Some(k));
        lines.extend(forms::acts(results, &scope(), acts, cx));
        (
            Err(row.state),
            encounters.folder(k).unwrap_or_default().to_owned(),
            encounters.folder_locked(k),
            k == CombatFolder::Runs && encounters.take_run_folder_focus(),
            lines,
        )
    } else {
        let save = sessions.folder_save(timeline, lock);
        let bar = kit::SaveBar::new(form.id(), "Save session folder", &save);
        let question = sessions.folder_question();
        let question = question.filter(|_| lock.is_none());
        let text = sessions.folder_text().to_owned();
        (
            Ok(bar),
            text,
            lock.is_some(),
            std::mem::take(&mut root.pages.campaigns.focus_session_folder),
            session_messages(root, question, cx),
        )
    };
    let help = match kind {
        None => {
            "Use a folder inside the campaign or an absolute path for notes, Timeline.md, Templates and Recordings."
        }
        Some(CombatFolder::Runs) => {
            "Use a folder inside the campaign or an absolute path for saved fights."
        }
        Some(CombatFolder::Encounters) => {
            "Use a folder inside the campaign, outside Campaign Package. If you move existing encounters, update their path links."
        }
        Some(CombatFolder::Groups) => {
            "Use a folder inside the campaign, outside Campaign Package. Existing groups stay in place."
        }
    };
    let edit = move |r: &mut SplatRoot, words: &str| match kind {
        Some(k) => r.app.encounters.set_folder(k, words),
        None => r.app.sessions.set_folder_text(words),
    };
    let label = title.to_lowercase();
    let id = match kind {
        None => "session_folder".into(),
        Some(k) => format!(
            "{}-{}",
            k.label().to_lowercase().replace(' ', "_"),
            active.id
        ),
    };
    let field = TextField::new(gpui::ElementId::Name(id.into()), text)
        .name(title)
        .disabled(disabled)
        .focus(focus)
        .on_change(kit::on_edit(cx, edit));
    let base = active.path.clone();
    let browse = kit::clicked(cx, move |r| {
        if let Some(path) = crate::hermetic::pick_folder_from(Some(&base)) {
            let relative = path
                .strip_prefix(&base)
                .ok()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(&path);
            edit(r, &relative.to_string_lossy());
        }
    });
    let input = field.with_browse(
        gpui::ElementId::Name(format!("browse-{label}").into()),
        |b| {
            b.name(format!("Browse for {label}"))
                .density(Density::Read)
                .blocked(
                    disabled.then_some("Finish the current action before changing this folder."),
                )
                .on_click(browse)
        },
    );
    let owner = active.clone();
    let on_save = kit::clicked(cx, move |r| {
        let app = &mut r.app;
        match kind {
            None => app
                .sessions
                .folder_act(&app.timeline, crate::sessions::page::FolderAct::Save),
            Some(k) => app.encounters.save_folder(k, &owner),
        }
    });
    let on_discard = kit::clicked(cx, move |r| match kind {
        None => r.app.sessions.discard_folder(),
        Some(k) => r.app.encounters.discard_folder(k),
    });
    let has_key = campaign_list::campaign_save(root) == Some(form);
    let save = match row {
        Ok(bar) => {
            let bar = bar.key(has_key).on_save(on_save);
            let bar = match disabled {
                true => bar,
                false => bar.on_discard(on_discard),
            };
            bar.into_any_element()
        }
        Err(state) => kit::SaveRow::new(form, format!("Save {label}"), &state)
            .shared_key(has_key)
            .discard_locked(disabled)
            .on_save(on_save)
            .on_discard(on_discard)
            .into_any_element(),
    };
    let field = kit::v_flex().gap(XS).child(input).child(kit::help(help));
    kit::v_flex()
        .id(gpui::ElementId::Name(
            format!("folder-{}-{}", active.id, form.id()).into(),
        ))
        .key_context(super::super::save::scope(form))
        .gap(S)
        .child(block.field(field).save_row(save).end())
        .children(messages)
        .into_any_element()
}

/// The question before a new session folder leaves files behind, what stops it, and its result.
fn session_messages(
    root: &SplatRoot,
    question: Option<String>,
    cx: &Context<SplatRoot>,
) -> Vec<AnyElement> {
    use crate::sessions::page::FolderAct;
    let act = |id: &'static str, label: &'static str, act| {
        kit::Button::secondary(id, label)
            .density(Density::Read)
            .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                root.app.sessions.folder_act(&root.app.timeline, act)
            }))
    };
    let question = question.map(|words| {
        let without = "Save without moving";
        kit::Message::new(kit::Tone::Warning, words)
            .action(act(
                "session-folder-move",
                "Move files and save",
                FolderAct::Move,
            ))
            .action(act(
                "session-folder-keep",
                without,
                FolderAct::WithoutMoving,
            ))
    });
    let sessions = &root.app.sessions;
    let problem = sessions.folder_problem();
    let problem = problem.map(|words| kit::Message::new(kit::Tone::Error, words));
    let standing = question.into_iter().chain(problem);
    let mut rows: Vec<_> = standing.map(IntoElement::into_any_element).collect();
    rows.extend(kit::acts(
        "session-folder-acts",
        &scope(),
        sessions.acts.of("folder"),
        cx,
        |root| &mut root.app.sessions,
        |sessions| &mut sessions.acts,
    ));
    rows
}

fn dndbeyond(
    root: &mut SplatRoot,
    linked: Option<&str>,
    lock: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let (_, session) = root.app.settings.campaign_session();
    {
        let SplatRoot { app, ctx, .. } = root;
        app.dndbeyond
            .link_in_view(session.clone(), &app.campaigns, ctx);
    }
    let ddb = &root.app.dndbeyond;
    let state = if ddb.refreshing() {
        kit::Status::new(icons::BUSY, "Refreshing…", c.connection.busy)
    } else if session.is_none() {
        kit::Status::new(icons::OFFLINE, "Not connected", c.connection.offline)
    } else {
        kit::Status::new(icons::ONLINE, "Connected", c.connection.connected)
    };
    let refresh_lock = ddb.link_refresh_lock(lock, session.is_some());
    let refresh_session = session.clone();
    let heading = HeadingRow::new("D&D Beyond")
        .note(HeadingNote::Status(state))
        .action(
            Button::quiet("ddb-refresh-list", "Refresh list")
                .icon(icons::REFRESH)
                .blocked(refresh_lock)
                .on_click(kit::clicked(cx, move |root| {
                    if let Some(session) = refresh_session.clone() {
                        let SplatRoot { app, ctx, .. } = root;
                        app.dndbeyond.refresh_link(session, &app.campaigns, ctx);
                    }
                })),
        );
    let mut block = kit::v_flex().gap(XS);
    if session.is_none() {
        block = block.child(
            kit::wrapping_row()
                .gap(XS)
                .child(kit::secondary_text(if linked.is_some() {
                    "Showing the saved name. Connect in"
                } else {
                    "Connect in"
                }))
                .child(
                    Link::new("link-open-settings", "Settings")
                        .small()
                        .on_click(cx.listener(|root, _, _, cx| {
                            root.app.settings_tab = crate::SettingsTab::default();
                            root.app.settings.focus_sign_in();
                            root.show_page(crate::Page::Settings, cx);
                        })),
                )
                .child(kit::secondary_text("to refresh the list.")),
        );
    }
    block = block.children(campaign_list::link_dropdown(root, lock, cx));
    if let Some(id) = linked {
        let mut facts = kit::wrapping_row().gap(S);
        if let Some(remote) = root.app.dndbeyond.remotes().find(|remote| remote.id == id) {
            if let Some(dm) = remote.dm {
                facts = facts.child(kit::body_text(format!("DM: {dm}")));
            }
            if let Some(count) = remote.players {
                facts = facts.child(kit::body_text(format!("Players: {count}")));
            }
        }
        let url = format!("https://www.dndbeyond.com/campaigns/{id}");
        facts = facts.child(
            Link::new("ddb-open-campaign", "Open D&D Beyond campaign")
                .on_click(move |_, _, cx| cx.open_url(&url)),
        );
        block = block.child(facts);
    }
    if root.app.dndbeyond.loaded() && root.app.dndbeyond.remotes().next().is_none() {
        block = block.child(kit::body_text("This account has no campaigns."));
    }
    ValueBlock::new(heading, false)
        .field(block)
        .end()
        .into_any_element()
}
