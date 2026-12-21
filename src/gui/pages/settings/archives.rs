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
    let row = Type::Small.line_px() + XS;
    let available = window.viewport_size().height - row * 19.0;
    ((available / row) as usize).max(5)
}
type Totals = HashMap<Uuid, Counts>;

pub(super) struct Scan {
    campaigns: Vec<Campaign>,
    counts: Totals,
    job: Option<Receiver<Totals>>,
}

pub(super) fn rescan(root: &mut SplatRoot) {
    root.pages.settings.scan = None;
}

pub(super) fn poll(root: &mut SplatRoot, menu_open: bool) {
    let state = &mut root.pages.settings;
    if let Some(dialog) = &mut state.archives {
        dialog.poll();
    }
    let campaigns = root.app.campaigns.all();
    if root.app.page != crate::Page::Settings
        || root.app.settings_tab != crate::SettingsTab::Account
        || campaigns.is_empty()
    {
        if let Some(scan) = &mut state.scan {
            scan.campaigns.clear();
        }
        return;
    }
    if state.scan.as_ref().is_none_or(|s| s.campaigns != campaigns) {
        let list = campaigns.to_vec();
        let job = root.ctx.background(move || {
            let now = SystemTime::now();
            list.iter()
                .filter_map(|c| Some((c.id, Counts::read(c, now).ok()?)))
                .collect()
        });
        state.scan = Some(Scan {
            campaigns: campaigns.to_vec(),
            counts: state.scan.take().map(|s| s.counts).unwrap_or_default(),
            job: Some(job),
        });
    }
    if !menu_open
        && let Some(scan) = &mut state.scan
        && let Some(job) = &scan.job
    {
        match job.try_recv() {
            Ok(answer) => scan.counts = answer,
            Err(TryRecvError::Disconnected) => {}
            Err(TryRecvError::Empty) => return,
        }
        scan.job = None;
    }
}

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
    if super::campaign_list::list_lock(root).is_some() {
        return;
    }
    let Some(c) = root.app.campaigns.all().iter().find(|c| c.id == id) else {
        return;
    };
    let age = age.unwrap_or(DEFAULT_AGE);
    let capacity = root
        .pages
        .settings
        .scan
        .as_ref()
        .and_then(|s| s.counts.get(&id))
        .map_or(usize::MAX, |n| n.matches[0]);
    root.pages.settings.archives = Some(Cleanup {
        campaign: c.clone(),
        capacity,
        age,
        page: 0,
        step: Step::read(c, age, &root.ctx),
    });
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
    fn poll(&mut self) {
        let next = match &self.step {
            Step::Reading(job) => job.try_recv().map(|value| value.map(Step::Review)),
            Step::Deleting(job) => job.try_recv().map(|report| Ok(Step::Done(report))),
            _ => return,
        };
        self.step = match next {
            Ok(Ok(step)) => step,
            Err(TryRecvError::Empty) => return,
            Ok(Err(error)) => failed(error),
            _ => failed("The archive clean-up stopped. Check the campaign folder.".into()),
        };
    }
}

fn failed(error: String) -> Step {
    Step::Done(Report {
        faults: vec![error],
        ..Default::default()
    })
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
        cleanup.step = failed("The campaign changed. Preview the archives again.".into());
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

fn show_age(root: &mut SplatRoot, id: Uuid, age: usize) {
    if let Some(review) = &mut root.pages.settings.archives
        && review.campaign.id == id
        && matches!(review.step, Step::Reading(_) | Step::Review(_))
    {
        review.age = age;
        review.page = 0;
        review.step = Step::read(&review.campaign, age, &root.ctx);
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
        .campaign_label(cleanup.campaign.id)
        .unwrap_or_else(|| cleanup.campaign.name.clone());
    let per = page_size(window);
    let frame = match &cleanup.step {
        Step::Deleting(_) => {
            return Some(
                Dialog::new("archives-deleting", format!("Deleting archives in {name}…"))
                    .present(window, cx),
            );
        }
        Step::Done(report) => {
            let close =
                Button::secondary("archives-cancel", "Close").on_click(kit::clicked(cx, close));
            let frame = Dialog::new("archive-result", format!("Archives in {name}")).action(close);
            let permanent = report.deleted - report.trashed;
            let summary = match (report.trashed, permanent) {
                (0, 0) => "No archives removed.".to_string(),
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
                rows(frame, summary, cleanup.page, per, None, &report.faults, cx)
            }
        }
        _ => {
            let id = cleanup.campaign.id;
            let ages = Segmented::new(
                "archive-age-days",
                AGES.map(|d| format!("{d} days")),
                cleanup.age,
            )
            .on_select(kit::on_edit(cx, move |r, &age| show_age(r, id, age)));
            let body = (Type::Small.line_px() + XS) * (cleanup.capacity.clamp(5, per) + 10) as f32;
            let selector = kit::h_flex()
                .gap(S)
                .child(kit::secondary_text("Older than"))
                .child(ages);
            let keep = Button::secondary("archives-cancel", "Keep the archives")
                .on_click(kit::clicked(cx, close));
            let frame = Dialog::new("archive-preview", format!("Clean up archives in {name}"))
                .stable_review(body)
                .child(kit::secondary_text(
                    cleanup.campaign.path.display().to_string(),
                ))
                .child(kit::secondary_text(
                    "Archives are spare copies. They may contain edits missing from your notes.",
                ))
                .child(selector)
                .action(keep);
            if let Step::Review(preview) = &cleanup.step {
                let total = preview.count();
                let summary = format!("{} older than {} days.", count(total), AGES[cleanup.age]);
                let mut frame = rows(
                    frame,
                    summary,
                    cleanup.page,
                    per,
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
                    let (warning, label) = match preview.permanent {
                        0 => (
                            format!("This moves {all} to the Trash. Splat can’t undo this."),
                            "Move to Trash",
                        ),
                        n if n == total => (
                            format!("This disk has no Trash. Splat will delete {all} for good."),
                            "Delete for good",
                        ),
                        n => (
                            format!(
                                "Splat will delete {} for good and move {} to the Trash. Splat can’t undo this.",
                                count(n),
                                count(total - n)
                            ),
                            "Delete archives",
                        ),
                    };
                    let confirm = Button::destructive("archives-delete", label)
                        .on_click(kit::clicked(cx, delete));
                    frame = frame
                        .child(kit::gap(XS))
                        .child(Message::new(Tone::Warning, warning))
                        .action(confirm);
                } else if let Some((suggestion, age)) = notice(root, id)
                    && age < cleanup.age
                {
                    let show =
                        Button::quiet("archives-show-younger", format!("Show {} days", AGES[age]))
                            .on_click(kit::clicked(cx, move |r| show_age(r, id, age)));
                    frame = frame.child(
                        kit::wrapping_row()
                            .gap(S)
                            .child(kit::secondary_text(suggestion))
                            .child(show),
                    );
                }
                frame
            } else {
                frame.child(kit::secondary_text("Checking archives…"))
            }
        }
    };
    Some(frame.on_escape(kit::on_act(cx, close)).present(window, cx))
}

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
        .gap(S)
        .child(kit::text(Type::Strong, c.text, summary));
    if total > per_page {
        heading = heading.child(
            kit::Pager::new(
                "archives",
                page.checked_sub(1),
                (end < total).then_some(page + 1),
            )
            .density(Density::Read)
            .count(format!("Page {} of {}", page + 1, total.div_ceil(per_page)))
            .on_turn(kit::on_edit(cx, |root, &page| {
                if let Some(cleanup) = &mut root.pages.settings.archives {
                    cleanup.page = page;
                }
            }))
            .pl(S),
        );
    }
    frame = frame.child(heading);
    let mut list = kit::v_flex().flex_none().gap(XS);
    if total > 0 && (preview.is_some() || total > per_page) {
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
