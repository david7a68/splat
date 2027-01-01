use crate::gui::kit::{self, Button, Link, Pane, TextField};
use crate::gui::pages::encounters::settings as forms;
use crate::gui::pages::settings::{self, campaign_list};
use crate::gui::theme::{Density, FORM_WIDTH, L, S, Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons};
use crate::persistence::Campaign;
use crate::sessions::page::FolderAct;
use crate::{CombatFolder, SettingsForm};
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window};
use gpui::{div, prelude::FluentBuilder as _};

/// A setting under its title, with its state and an action in the title's line.
fn block(
    title: &str,
    beside: Option<(kit::Status, Button)>,
    first: bool,
    body: impl IntoElement,
) -> gpui::Div {
    let height = Density::Read.control();
    let above = L - (height - Type::Group.line_px()) / 2.0;
    let mut heading = kit::h_flex().gap(S).min_h(height);
    heading = heading.child(kit::text::group_label(title.to_owned(), 0));
    if let Some((status, action)) = beside {
        let action = action.density(Density::Read);
        heading = heading.child(kit::status(&status)).child(div().flex_1());
        heading = heading.child(action);
    }
    let block = kit::v_flex().w_full().max_w(FORM_WIDTH);
    let block = block.when(!first, |block| block.pt(above));
    block.child(heading).child(kit::gap(XS)).child(body)
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let lock = root.app.blocked_campaign_edit();
    let Some(campaign) = root.app.campaigns.active_campaign() else {
        return kit::secondary_text("Select a campaign, or add one in Settings.")
            .into_any_element();
    };
    let identity = {
        let named = campaign.clone();
        let folder = campaign_list::FolderState::of(root, &campaign);
        let rename = Button::quiet(campaign_list::id("campaign-rename", campaign.id), "Rename")
            .density(Density::Read)
            .blocked(folder.rename_lock(root))
            .on_click(kit::clicked(cx, move |root| {
                campaign_list::start_rename(root, &named)
            }));
        let back = "campaign-rename";
        let name = campaign_list::name(root, &campaign, Type::Heading, &campaign.name, back, cx);
        let words = campaign.path.display().to_string();
        let path = kit::body_text(words.clone());
        let copied = root.copied.as_ref().and_then(kit::Copied::owner) == Some(&words);
        let copy = Button::quiet("link-copy-path", "Copy path")
            .density(Density::Read)
            .copied(copied)
            .on_click(cx.listener(move |root, _, window, cx| {
                let words = words.clone();
                root.copied = Some(kit::Copied::write(words.clone(), words, window, cx));
            }));
        let acts = kit::wrapping_row()
            .gap_x(L)
            .when(campaign.path.is_dir(), |acts| {
                acts.child(kit::OpenFile::Folder(campaign.path.clone()).link("link-open-folder"))
            })
            .when(folder.can_choose(), |acts| {
                let choose = campaign_list::folder_button(root, campaign.id, cx);
                acts.child(kit::button::line([choose]))
            });
        let refusal = campaign_list::folder_refusal(root, &campaign);
        let body = kit::v_flex().gap(XS).child(name).child(path);
        let body = body.child(acts.child(copy)).children(refusal);
        let beside = Some((folder.status(), rename));
        block("Campaign folder", beside, true, body)
    };
    root.app.encounters.poll(&root.ctx, &root.app.campaigns);
    let details = kit::QuietSection::new("link-technical", "Technical details")
        .child(kit::body_text(format!("ID: {}", campaign.id)))
        .when_some(root.app.encounters.settings_file(), |section, path| {
            section.child(kit::help(format!("Splat keeps these settings in {path}.")))
        });
    let overview = kit::v_flex()
        .child(identity)
        .child(dndbeyond(root, &campaign, lock, cx))
        .child(kit::gap(S))
        .child(folder(root, &campaign, None, lock, cx));
    let folders = CombatFolder::ALL.map(|kind| folder(root, &campaign, Some(kind), lock, cx));
    let folders = kit::v_flex().children(folders);
    let groups = kit::FormLayout::new(root.page_width(window, cx)).groups(overview, folders);
    Pane::new("campaign-link")
        .children(lock.map(kit::secondary_text))
        .child(groups)
        .child(kit::gap(S))
        .child(details)
        .child(kit::gap(L))
        .messages(settings::footer(root, false, cx))
        .into_any_element()
}

/// The session folder (`kind` is none), or one of the three combat folders.
fn folder(
    root: &mut SplatRoot,
    active: &Campaign,
    kind: Option<CombatFolder>,
    lock: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let form = kind.map_or(SettingsForm::SessionFolder, SettingsForm::CombatFolder);
    let title = kind.map_or("Session folder", |k| k.label());
    let label = title.to_lowercase();
    let first = kind.is_none() || kind == Some(CombatFolder::Runs);
    let crate::Splat {
        encounters,
        sessions,
        timeline,
        ..
    } = &mut root.app;
    let (save, text, disabled, focus, messages) = if let Some(k) = kind {
        let Some(save) = encounters.folder_save(k, active) else {
            if encounters.settings_read_error().is_some() {
                // The footer names the failed file once for all three folders.
                return div().into_any_element();
            }
            let busy = kit::Status::new(icons::BUSY, "Loading…", colors().connection.busy);
            return block(title, None, first, kit::status(&busy)).into_any_element();
        };
        let mut lines = forms::notes(form.id(), encounters.folder_notes(k, active), cx);
        let acts = encounters.settings_results(Some(k));
        lines.extend(forms::acts(form.id(), acts, cx));
        (
            save,
            encounters.folder(k).unwrap_or_default().to_owned(),
            false,
            k == CombatFolder::Runs && std::mem::take(&mut encounters.run_folder_focus),
            lines,
        )
    } else {
        let save = sessions.folder_save(timeline, lock);
        let question = sessions.folder_question().filter(|_| lock.is_none());
        let text = sessions.typed_folder().to_owned();
        let focus =
            std::mem::take(&mut root.pages.campaigns.focus_session_folder) && lock.is_none();
        let messages = session_messages(root, question, cx);
        (save, text, lock.is_some(), focus, messages)
    };
    let help = match kind {
        None => {
            "Holds the session notes, Timeline.md, Templates and Recordings. Use a folder in the campaign, or a full path."
        }
        Some(CombatFolder::Runs) => {
            "Holds the saved fights. Use a folder in the campaign, or a full path."
        }
        Some(CombatFolder::Encounters) => {
            "Holds the encounters. Use a folder in the campaign, outside Campaign Package. Splat moves no files. After you move encounters yourself, update the path links to them."
        }
        Some(CombatFolder::Groups) => {
            "Holds the encounter groups. Use a folder in the campaign, outside Campaign Package. The groups that you have stay where they are."
        }
    };
    let edit = move |r: &mut SplatRoot, words: &str| match kind {
        Some(k) => r.app.encounters.set_folder(k, words),
        None => r.app.sessions.set_folder_text(words),
    };
    let id = match kind {
        None => "session_folder".into(),
        Some(_) => format!("{}-{}", label.replace(' ', "_"), active.id),
    };
    let base = active.path.clone();
    let browse = kit::clicked(cx, move |r| {
        if let Some(path) = crate::hermetic::pick_folder(Some(&base)) {
            let relative = path.strip_prefix(&base).ok();
            let relative = relative.filter(|p| !p.as_os_str().is_empty());
            edit(r, &relative.unwrap_or(&path).to_string_lossy());
        }
    });
    let field = TextField::new(gpui::ElementId::Name(id.into()), text)
        .name(title)
        .disabled(disabled)
        .focus(focus)
        .on_change(kit::on_edit(cx, edit))
        .with_browse(
            gpui::ElementId::Name(format!("browse-{label}").into()),
            |b| {
                b.name(format!("Browse for {label}"))
                    .density(Density::Read)
                    .blocked(
                        disabled
                            .then_some("Finish the current action before changing this folder."),
                    )
                    .on_click(browse)
            },
        );
    let owner = active.clone();
    let reveal = save.changed && root.pages.save.in_form(form) && root.undo.notice.is_some();
    let save = kit::SaveBar::new(form.id(), format!("Save {label}"), &save)
        .key(campaign_list::campaign_save(root) == Some(form))
        .on_save(kit::clicked(cx, move |r| match kind {
            None => (r.app.sessions).folder_act(&r.app.timeline, FolderAct::Save),
            Some(k) => r.app.encounters.save_folder(k, &owner),
        }))
        .on_discard(kit::clicked(cx, move |r| match kind {
            None => {
                let lock = r.app.blocked_campaign_edit();
                r.app.sessions.discard_folder_when(lock);
            }
            Some(k) => r.app.encounters.discard_folder(k),
        }));
    let field = kit::v_flex().gap(XS).child(field).child(kit::help(help));
    let field = kit::v_flex()
        .child(field)
        .child(save)
        .when(reveal, |field| {
            field
                .relative()
                .child(kit::on_prepaint(|group, window, cx| {
                    if window.last_input_was_keyboard() {
                        kit::reveal::ask(group, kit::reveal::Align::Least, window, cx);
                    }
                }))
        });
    kit::v_flex()
        .id(gpui::ElementId::Name(
            format!("folder-{}-{}", active.id, form.id()).into(),
        ))
        .key_context(super::super::save::scope(form))
        .gap(S)
        .child(block(title, None, first, field))
        .children(messages)
        .into_any_element()
}

/// The question before a new session folder leaves files behind, what stops it, and its result.
fn session_messages(
    root: &SplatRoot,
    question: Option<String>,
    cx: &Context<SplatRoot>,
) -> Vec<AnyElement> {
    let act = |id: &'static str, label: &'static str, act| {
        kit::Button::secondary(id, label)
            .density(Density::Read)
            .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                root.app.sessions.folder_act(&root.app.timeline, act)
            }))
    };
    let sessions = &root.app.sessions;
    let question = question.map(|words| {
        let without = "Save without moving";
        kit::Message::new(kit::Tone::Warning, words)
            .action(
                act(
                    "session-folder-move",
                    "Move files and save",
                    FolderAct::Move,
                )
                .blocked(sessions.folder_move_wait()),
            )
            .action(act(
                "session-folder-keep",
                without,
                FolderAct::WithoutMoving,
            ))
    });
    // The session and combat folders can report the same failed campaign read.
    let shared = root.app.encounters.settings_read_error();
    let problem = sessions.folder_problem().and_then(|words| {
        match shared.and_then(|why| words.strip_suffix(why)) {
            Some("") => None,
            Some(prefix) => Some(format!("{prefix}Choose Check Packages for details.")),
            None => Some(words),
        }
    });
    let problem = problem.map(|words| {
        if sessions.folder_changed_outside() {
            let review = act(
                "session-folder-review",
                "Review saved folder",
                FolderAct::Review,
            );
            kit::Message::new(kit::Tone::Warning, words)
                .action(review.blocked(root.app.blocked_campaign_edit()))
        } else if sessions.can_retry_saved_folder() {
            let retry = Button::secondary("session-folder-retry", "Retry saved folder")
                .density(Density::Read)
                .blocked(root.app.blocked_campaign_edit())
                .on_click(kit::clicked(cx, |root| {
                    let lock = root.app.blocked_campaign_edit();
                    root.app.sessions.retry_saved_folder(lock);
                }));
            kit::Message::new(kit::Tone::Error, words).action(retry)
        } else {
            kit::Message::new(kit::Tone::Error, words)
        }
    });
    let standing = question.into_iter().chain(problem);
    let mut rows: Vec<_> = standing.map(IntoElement::into_any_element).collect();
    rows.extend(kit::acts(
        "session-folder-acts",
        sessions.acts.of("folder"),
        cx,
        |root| &mut root.app.sessions,
        |sessions| &mut sessions.acts,
    ));
    rows
}

fn dndbeyond(
    root: &mut SplatRoot,
    campaign: &Campaign,
    lock: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let (_, session) = root.app.settings.campaign_session();
    let ddb = &mut root.app.dndbeyond;
    ddb.refresh_first(session.as_ref(), &root.ctx);
    let linked = campaign.dndbeyond_campaign_id.as_deref();
    let connected = session.is_some();
    let missing = ddb.missing_link(campaign);
    let state = if !connected {
        kit::Status::new(icons::OFFLINE, "Not connected", c.connection.offline)
    } else if ddb.refreshing() {
        kit::Status::new(icons::BUSY, "Refreshing…", c.connection.busy)
    } else if ddb.refresh_error().is_some() {
        kit::Status::new(icons::WARN, "Refresh failed", c.result.warning)
    } else if missing {
        kit::Status::new(icons::WARN, "Check link", c.result.warning)
    } else {
        kit::Status::new(icons::ONLINE, "Connected", c.connection.connected)
    };
    let refresh = Button::quiet("ddb-refresh-list", "Refresh list")
        .icon(icons::REFRESH)
        .blocked(
            lock.or((!connected).then_some("Connect to D&D Beyond in Settings first."))
                .or(ddb.refreshing().then_some("Already refreshing.")),
        )
        .on_click(kit::clicked(cx, move |root| {
            if let Some(session) = session.clone() {
                root.app.dndbeyond.refresh(session, &root.ctx);
            }
        }));
    let mut body = kit::v_flex().gap(XS);
    if !connected {
        let connect = if linked.is_some() {
            "Showing the saved name. Connect in"
        } else {
            "Connect in"
        };
        let settings = Link::new("link-open-settings", "Settings").small();
        body = body.child(
            kit::wrapping_row()
                .gap(XS)
                .child(kit::secondary_text(connect))
                .child(settings.on_click(cx.listener(|root, _, _, cx| {
                    root.app.settings_tab = crate::SettingsTab::Account;
                    root.app.settings.focus_sign_in();
                    root.show_page(crate::Page::Settings, cx);
                })))
                .child(kit::secondary_text("to refresh the list.")),
        );
    }
    body = body.child(link_choice(root, campaign, lock, cx));
    let ddb = &root.app.dndbeyond;
    if let Some(id) = linked {
        let remote = ddb.remote(id);
        let dm = remote.and_then(|remote| Some(format!("DM: {}", remote.dm.as_ref()?)));
        let players = remote.and_then(|remote| Some(format!("Players: {}", remote.players?)));
        let url = format!("https://www.dndbeyond.com/campaigns/{id}");
        let open = if missing {
            format!("Open D&D Beyond campaign #{id}")
        } else {
            "Open D&D Beyond campaign".into()
        };
        body = body.child(
            kit::wrapping_row()
                .gap(S)
                .children(dm.into_iter().chain(players).map(kit::body_text))
                .child(
                    Link::new("ddb-open-campaign", open)
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                ),
        );
    }
    if ddb.listed() && ddb.remotes.is_empty() {
        body = body.child(kit::body_text("This account has no campaigns."));
    }
    block("D&D Beyond", Some((state, refresh)), false, body).into_any_element()
}

fn link_choice(
    root: &SplatRoot,
    campaign: &Campaign,
    lock: Option<&'static str>,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let choices = root.app.dndbeyond.link_choices(&root.app.campaigns);
    if choices.is_empty() {
        return kit::v_flex().child(kit::help(
            "Link unknown. Check the campaign file in Packages.",
        ));
    }
    let options = choices
        .iter()
        .map(|(id, name, _)| (id.clone(), name.clone()));
    let mut dropdown = kit::Dropdown::keyed(
        campaign_list::id("ddb_link", campaign.id),
        "D&D Beyond campaign link",
        options,
        Some(campaign.dndbeyond_campaign_id.clone()),
    );
    for (key, _, reason) in choices {
        if let Some(reason) = reason {
            dropdown = dropdown.blocked_choice(key, reason);
        }
    }
    let owner = campaign.id;
    let select = kit::on_edit(cx, move |root, id: &Option<String>| {
        let app = &mut root.app;
        if app.campaigns.active_id() == Some(owner) && app.blocked_campaign_edit().is_none() {
            app.dndbeyond.choose_link(&mut app.campaigns, id.clone());
        }
    });
    kit::v_flex()
        .gap(XS)
        .child(dropdown.blocked(lock).on_select(select))
        .child(kit::help("Applies at once. Each change has Undo."))
}
