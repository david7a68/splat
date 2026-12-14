//! The campaign row owns the choice of folder, even when another campaign is active.
use crate::{
    gui::{
        SplatRoot, icons,
        kit::{self, Button, Dialog, Message, Segmented, Status, Tone},
        theme::{Density, L, S, Type, TypeFace, XS, colors},
    },
    persistence::Campaign,
    settings::archives::{AGES, Counts, Preview, Report},
};
use gpui::{AnyElement, Context, ParentElement, Styled};
use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, TryRecvError},
    time::SystemTime,
};
use uuid::Uuid;

const DEFAULT_AGE: usize = 2;
fn page_size(window: &gpui::Window) -> usize {
    // Leave room for the title, age, action and folder headings, including long paths.
    let row = Type::Small.line_px() + XS;
    let available = window.viewport_size().height - row * 19.0;
    ((available / row) as usize).max(5)
}

/// One background scan per visit to the campaign list. Dropping the receiver
/// on reload or a change of registration also discards any late answer.
pub(super) struct Scan {
    campaigns: Vec<Campaign>,
    counts: HashMap<Uuid, Counts>,
    state: Progress,
}

enum Progress {
    Reading(Receiver<HashMap<Uuid, Counts>>),
    Ready,
    Stale,
}

pub(super) fn rescan(root: &mut SplatRoot) {
    if let Some(scan) = &mut root.pages.settings.scan {
        scan.state = Progress::Stale;
    }
}

pub(super) fn poll(root: &mut SplatRoot, menu_open: bool) {
    let state = &mut root.pages.settings;
    if let Some(cleanup) = &mut state.archives {
        cleanup.poll();
    }
    let campaigns = root.app.campaigns.all();
    if root.app.page != crate::Page::Settings
        || root.app.settings_tab != crate::SettingsTab::Account
        || campaigns.is_empty()
    {
        if let Some(scan) = &mut state.scan {
            scan.state = Progress::Stale;
        }
        return;
    }
    let scan = state.scan.get_or_insert_with(|| Scan {
        campaigns: Vec::new(),
        counts: HashMap::new(),
        state: Progress::Stale,
    });
    if scan.campaigns != campaigns {
        let folders: HashMap<_, _> = campaigns.iter().map(|c| (c.id, &c.path)).collect();
        for old in &scan.campaigns {
            if folders.get(&old.id).copied() != Some(&old.path) {
                scan.counts.remove(&old.id);
            }
        }
        scan.campaigns = campaigns.to_vec();
        scan.state = Progress::Stale;
    }
    if matches!(scan.state, Progress::Stale) {
        let list = campaigns.to_vec();
        let job = root.ctx.background(move || {
            let now = SystemTime::now();
            list.iter()
                .filter_map(|campaign| {
                    Counts::read(campaign, now)
                        .ok()
                        .map(|counts| (campaign.id, counts))
                })
                .collect()
        });
        scan.state = Progress::Reading(job);
    }
    // Don't remove a cleanup command while the menu has the keyboard.
    if !menu_open && let Progress::Reading(job) = &scan.state {
        match job.try_recv() {
            Ok(counts) => {
                scan.counts = counts;
                scan.state = Progress::Ready;
            }
            Err(TryRecvError::Disconnected) => scan.state = Progress::Ready,
            Err(TryRecvError::Empty) => {}
        }
    }
}

/// Prefer the default threshold. When only more recent copies qualify, show
/// the oldest available threshold and open the preview at that same age.
pub(super) fn notice(root: &SplatRoot, id: Uuid) -> Option<(String, usize)> {
    let counts = root.pages.settings.scan.as_ref()?.counts.get(&id)?;
    let age = (0..=DEFAULT_AGE).rev().find(|&i| counts.matches[i] > 0)?;
    let prefix = if counts.incomplete { "At least " } else { "" };
    Some((
        format!(
            "{prefix}{} older than {} days",
            count(counts.matches[age]),
            AGES[age]
        ),
        age,
    ))
}

pub(super) struct Cleanup {
    campaign: Campaign,
    /// The largest age group from the scan when the dialog opened.
    capacity: usize,
    age: usize,
    page: usize,
    step: Step,
}

enum Step {
    Reading(Receiver<Result<Preview, String>>),
    Review(Preview),
    Deleting(Receiver<Report>),
    Done(Report),
}

pub(super) fn open(root: &mut SplatRoot, id: Uuid, age: Option<usize>) {
    if root
        .app
        .campaigns
        .list_lock(root.app.blocked_switch())
        .is_some()
    {
        return;
    }
    if let Some(campaign) = root.app.campaigns.all().iter().find(|c| c.id == id) {
        let age = age
            .or_else(|| notice(root, id).map(|(_, age)| age))
            .unwrap_or(DEFAULT_AGE);
        let capacity = root
            .pages
            .settings
            .scan
            .as_ref()
            .and_then(|scan| scan.counts.get(&id))
            .map_or(usize::MAX, |counts| counts.matches[0]);
        root.pages.settings.archives = Some(Cleanup {
            campaign: campaign.clone(),
            capacity,
            age,
            page: 0,
            step: Step::read(campaign, age, &root.ctx),
        });
    }
}

impl Step {
    fn read(campaign: &Campaign, age: usize, ctx: &crate::state_context::StateContext) -> Self {
        let selected = campaign.clone();
        Self::Reading(
            ctx.background(move || Preview::read(&selected, AGES[age], SystemTime::now())),
        )
    }
}

impl Cleanup {
    pub(super) fn poll(&mut self) {
        let next = match &self.step {
            Step::Reading(job) => job.try_recv().map(|answer| answer.map(Step::Review)),
            Step::Deleting(job) => job.try_recv().map(|report| Ok(Step::Done(report))),
            _ => return,
        };
        let error = match next {
            Ok(Ok(step)) => {
                self.step = step;
                return;
            }
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                "The archive clean-up stopped. Check the campaign folder.".into()
            }
            Ok(Err(error)) => error,
        };
        self.step = Step::Done(Report {
            trashed: 0,
            deleted: 0,
            faults: vec![error],
        });
    }
}

fn close(root: &mut SplatRoot) {
    let state = &mut root.pages.settings;
    if let Some(cleanup) = state.archives.take()
        && matches!(cleanup.step, Step::Done(_))
    {
        rescan(root);
    }
}

fn delete(root: &mut SplatRoot) {
    let Some(cleanup) = &mut root.pages.settings.archives else {
        return;
    };
    let Step::Review(preview) = &mut cleanup.step else {
        return;
    };
    let preview = std::mem::take(preview);
    cleanup.page = 0;
    let campaign = &cleanup.campaign;
    if !root
        .app
        .campaigns
        .all()
        .iter()
        .any(|c| c.id == campaign.id && c.path == campaign.path)
    {
        cleanup.step = Step::Done(Report {
            trashed: 0,
            deleted: 0,
            faults: vec!["The campaign changed. Preview the archives again.".into()],
        });
        return;
    }
    let campaign = campaign.clone();
    cleanup.step = Step::Deleting(root.ctx.background(move || preview.delete(&campaign)));
}

fn count(n: usize) -> String {
    if n == 0 {
        "0 archives".into()
    } else {
        crate::design::count(n, "archive", "archives")
    }
}

pub(super) fn dialog(
    root: &SplatRoot,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let cleanup = root.pages.settings.archives.as_ref()?;
    let name = root
        .app
        .campaigns
        .labeled_campaigns()
        .find(|(c, _)| c.id == cleanup.campaign.id)
        .map_or_else(|| cleanup.campaign.name.clone(), |(_, label)| label);
    let per_page = page_size(window);
    let frame = match &cleanup.step {
        Step::Reading(_) | Step::Review(_) => {
            let id = cleanup.campaign.id;
            let ages = Segmented::new(
                "archive-age-days",
                AGES.map(|days| format!("{days} days")),
                cleanup.age,
            )
            .on_select(cx.listener(move |root, age: &usize, _, cx| {
                if let Some(review) = &mut root.pages.settings.archives
                    && review.campaign.id == id
                    && matches!(review.step, Step::Reading(_) | Step::Review(_))
                {
                    review.age = *age;
                    review.page = 0;
                    review.step = Step::read(&review.campaign, *age, &root.ctx);
                    cx.notify();
                }
            }));
            // Keep the dialog and selector mounted across background reads.
            let capacity = cleanup.capacity.clamp(5, per_page);
            // Leave room for folder headings, age controls, summary and warning.
            let body = (Type::Small.line_px() + XS) * (capacity + 10) as f32;
            let frame = Dialog::new("archive-preview", format!("Clean up archives in {name}"))
                .stable_review(body)
                .child(kit::secondary_text(
                    cleanup.campaign.path.display().to_string(),
                ))
                .child(kit::secondary_text(
                    "Archives are spare copies. They may contain edits missing from your notes.",
                ))
                .child(
                    kit::h_flex()
                        .gap(S)
                        .child(kit::secondary_text("Older than"))
                        .child(ages),
                )
                .action(
                    super::Keep::Archives
                        .button("archives-cancel")
                        .on_click(kit::clicked(cx, close)),
                );
            let Step::Review(preview) = &cleanup.step else {
                return Some(
                    rows(
                        frame,
                        "Checking archives…".into(),
                        0,
                        per_page,
                        None,
                        &[],
                        cx,
                    )
                    .on_escape(super::act(cx, |root, _, cx| {
                        close(root);
                        cx.notify();
                    }))
                    .present(window, cx),
                );
            };
            let total = preview.count();
            let summary = format!("{} older than {} days.", count(total), AGES[cleanup.age]);
            let mut frame = rows(
                frame,
                summary,
                cleanup.page,
                per_page,
                Some(preview),
                &preview.faults,
                cx,
            );
            if total > 0 {
                let all = if total == 1 {
                    "this archive".into()
                } else {
                    format!("all {}", count(total))
                };
                let (warning, label) = if preview.permanent == 0 {
                    (
                        format!("This moves {all} to the Trash. Splat can’t undo this."),
                        "Move to Trash",
                    )
                } else if preview.permanent == total {
                    (
                        format!("This disk has no Trash. Splat will delete {all} for good."),
                        "Delete for good",
                    )
                } else {
                    (
                        format!(
                            "Splat will delete {} for good and move {} to the Trash. Splat can’t undo this.",
                            count(preview.permanent),
                            count(total - preview.permanent)
                        ),
                        "Delete archives",
                    )
                };
                frame = frame
                    .child(kit::gap(XS))
                    .child(Message::new(Tone::Warning, warning))
                    .destructive(
                        Button::destructive("archives-delete", label)
                            .on_click(kit::clicked(cx, delete)),
                    );
            } else if let Some((suggestion, age)) = notice(root, id)
                && age < cleanup.age
            {
                frame = frame.child(kit::secondary_text(format!("{suggestion}.")));
            }
            frame
        }
        Step::Deleting(_) => {
            return Some(
                Dialog::new("archives-deleting", format!("Deleting archives in {name}…"))
                    .present(window, cx),
            );
        }
        Step::Done(report) => {
            let frame = Dialog::new("archive-result", format!("Archives in {name}")).action(
                Button::secondary("archives-cancel", "Close").on_click(kit::clicked(cx, close)),
            );
            let permanent = report.deleted - report.trashed;
            let summary = match (report.trashed, permanent) {
                (0, 0) => "No archives removed.".to_owned(),
                (0, n) => format!("Deleted {} for good.", count(n)),
                (n, 0) => format!("Moved {} to the Trash.", count(n)),
                (n, m) => format!(
                    "Moved {} to the Trash. Deleted {} for good.",
                    count(n),
                    count(m)
                ),
            };
            if report.faults.is_empty() {
                frame.child(Message::new(Tone::Success, summary))
            } else {
                rows(
                    frame,
                    summary,
                    cleanup.page,
                    per_page,
                    None,
                    &report.faults,
                    cx,
                )
            }
        }
    };
    Some(
        frame
            .on_escape(super::act(cx, |root, _, cx| {
                close(root);
                cx.notify();
            }))
            .present(window, cx),
    )
}

/// Bound the work of each frame, and make every file and fault reachable by keyboard.
fn rows(
    mut frame: Dialog,
    summary: String,
    page: usize,
    per_page: usize,
    preview: Option<&Preview>,
    faults: &[String],
    cx: &mut Context<SplatRoot>,
) -> Dialog {
    let total = preview.map_or(0, Preview::count) + faults.len();
    let page = page.min(total.saturating_sub(1) / per_page);
    let first = page * per_page;
    let end = (first + per_page).min(total);
    let c = colors();
    let mut heading = kit::wrapping_row()
        .justify_between()
        .gap(S)
        .child(kit::text(Type::Strong, c.text, summary));
    if total > per_page {
        let go = |page| {
            kit::clicked(cx, move |root| {
                if let Some(cleanup) = &mut root.pages.settings.archives {
                    cleanup.page = page;
                }
            })
        };
        heading = heading.child(
            kit::h_flex()
                .gap(XS)
                .child(
                    Button::quiet("archives-prev", "Previous")
                        .density(Density::Read)
                        .blocked((first == 0).then_some("First page."))
                        .on_click(go(page.saturating_sub(1))),
                )
                .child(kit::secondary_text(format!(
                    "Page {} of {}",
                    page + 1,
                    total.div_ceil(per_page)
                )))
                .child(
                    Button::quiet("archives-next", "Next")
                        .density(Density::Read)
                        .blocked((end == total).then_some("Last page."))
                        .on_click(go(page + 1)),
                ),
        );
    }
    frame = frame.child(heading);
    let mut list = kit::v_flex().flex_none().gap(XS);
    if preview.is_some() || total == 0 || total > per_page {
        // Reserve one line per file and one for the folder, even on a short last page.
        // Wrapped names and additional folders can still take the space they need.
        list = list.min_h((Type::Small.line_px() + XS) * (per_page.min(total.max(5)) + 1) as f32);
    }
    let mut previous = None;
    for at in first..end {
        if let Some(error) = faults.get(at) {
            list = list.child(Message::new(Tone::Error, error.clone()).small());
        } else if let Some(preview) = preview {
            let (folder, label) = preview.entry(at - faults.len());
            if previous != Some(folder) {
                let title = if folder.as_os_str().is_empty() {
                    "Campaign folder".to_owned()
                } else {
                    folder.display().to_string()
                };
                list = list.child(
                    kit::status(&Status::new(icons::phosphor::FOLDER, title, c.muted)).pt(XS),
                );
                previous = Some(folder);
            }
            list = list.child(kit::text(Type::Small, c.text, label).pl(L));
        }
    }
    frame.child(kit::rule()).child(list)
}
