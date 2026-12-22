use crate::{
    gui::{
        SplatRoot, icons,
        kit::{self, Button, Dialog, Message, Segmented, Status, Tone},
        theme::{L, S, Type, TypeFace, XS, colors},
    },
    persistence::Campaign,
    settings::archives::{AGES, Counts, Line, Preview, Report},
};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled};
use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, TryRecvError},
    time::SystemTime,
};
use uuid::Uuid;
const DEFAULT_AGE: usize = 2;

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
    /// The rows that the longest preview needs, so another age never moves the choices.
    capacity: usize,
    age: usize,
    step: Step,
    lines: Vec<Line>,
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
    let mut cleanup = Cleanup {
        campaign: c.clone(),
        capacity,
        age,
        step: Step::Done(Report::default()),
        lines: Vec::new(),
    };
    cleanup.read(age, &root.ctx);
    root.pages.settings.archives = Some(cleanup);
}

impl Cleanup {
    fn read(&mut self, age: usize, ctx: &crate::state_context::StateContext) {
        let campaign = self.campaign.clone();
        let now = SystemTime::now();
        self.age = age;
        self.show(Step::Reading(
            ctx.background(move || Preview::read(&campaign, AGES[age], now)),
        ));
    }

    fn show(&mut self, step: Step) {
        self.lines = match &step {
            Step::Review(preview) => preview.lines(),
            Step::Done(report) => report.faults.iter().cloned().map(Line::Fault).collect(),
            _ => Vec::new(),
        };
        self.step = step;
    }

    fn poll(&mut self) {
        let next = match &self.step {
            Step::Reading(job) => job.try_recv().map(|value| value.map(Step::Review)),
            Step::Deleting(job) => job.try_recv().map(|report| Ok(Step::Done(report))),
            _ => return,
        };
        self.show(match next {
            Ok(Ok(step)) => step,
            Err(TryRecvError::Empty) => return,
            Ok(Err(error)) => failed(error),
            _ => failed("The archive clean-up stopped. Check the campaign folder.".into()),
        });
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
    let campaign = cleanup.campaign.clone();
    let now = root.app.campaigns.campaign(campaign.id);
    let step = if now.is_some_and(|now| now.path == campaign.path) {
        Step::Deleting(root.ctx.background(move || preview.delete(&campaign)))
    } else {
        failed("The campaign changed. Preview the archives again.".into())
    };
    cleanup.show(step);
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
        review.read(age, &root.ctx);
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
    let heading = |words: String| kit::text(Type::Strong, colors().text, words);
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
                frame
                    .child(heading(summary))
                    .children(cleanup.lines.iter().map(line))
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
            let rows = cleanup.capacity.clamp(5, 200) + 10;
            let body = (Type::Small.line_px() + XS) * rows as f32;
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
                let mut frame = frame.child(heading(summary));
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
                        .child(Message::new(Tone::Warning, warning))
                        .action(confirm);
                }
                frame.children(cleanup.lines.iter().map(line))
            } else {
                frame.child(kit::secondary_text("Checking archives…"))
            }
        }
    };
    Some(frame.on_escape(kit::on_act(cx, close)).present(window, cx))
}

fn line(line: &Line) -> AnyElement {
    let c = colors();
    match line {
        Line::Fault(words) => Message::new(Tone::Error, words.clone())
            .small()
            .into_any_element(),
        Line::Folder(name) => {
            let folder = Status::new(icons::phosphor::FOLDER, name.clone(), c.muted);
            kit::status(&folder).pt(XS).into_any_element()
        }
        Line::File(name) => kit::text(Type::Small, c.text, name.clone())
            .pl(L)
            .into_any_element(),
    }
}
