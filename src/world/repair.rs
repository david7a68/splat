//! The same source editor for broken notes in Campaign and World.
#![warn(deprecated)]
use super::file_fault::FileFault;
use crate::design::memo::Revised;
use crate::design::text_draft::{DraftKey, KeptCompare, TextDraft};
use crate::{
    design::{
        self,
        outcome::{
            Fault, FaultMessage, KeptOutcome, Messages, Notice, PaneFrame, Sentence, Severity,
            UndoStep, Verb,
        },
    },
    persistence::Campaign,
};
use uuid::Uuid;

pub fn editor_name(path: &str) -> String {
    format!("Note text: {path}")
}

pub fn refusal(
    campaign: &Campaign,
    path: &str,
    draft: &TextDraft,
) -> (Option<String>, Option<usize>) {
    static REFUSALS: splat::memo::Memo<(Option<String>, Option<usize>)> =
        splat::memo::Memo::new(64);
    REFUSALS.get_or(
        &[
            campaign.id.as_bytes(),
            path.as_bytes(),
            &draft.key().to_bytes(),
        ],
        || {
            let draft = draft.as_str();
            if let Some(rule) = crate::library::note_path_rule(path) {
                return (Some(rule.into()), None);
            }
            let (problem, line) = crate::content_workspace::repair_problem(path, draft);
            if problem.is_some() {
                return (problem, line);
            }
            match splat::content::Entry::parse(path, draft) {
                Ok(entry)
                    if entry.kind == "package"
                        || (entry.kind == "campaign" && entry.id != campaign.id) =>
                {
                    (Some(OWNERSHIP.into()), None)
                }
                Ok(_) => (None, None),
                Err(error) => (Some(error), None),
            }
        },
    )
}

pub const OWNERSHIP: &str = "Keep campaign ownership consistent with settings.";

#[derive(Debug)]
pub enum OpenError {
    Unread(FileFault),
    Words(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RepairOwner {
    campaign: Uuid,
    path: String,
}

design::results::result_scope!(RepairOwner, campaign: Uuid);

enum RepairUndo {
    Discard { owner: RepairOwner, draft: String },
    Reload { owner: RepairOwner, draft: String },
}

impl RepairUndo {
    fn draft(&self) -> &str {
        match self {
            Self::Discard { draft, .. } | Self::Reload { draft, .. } => draft,
        }
    }
}

impl design::results::Kept for RepairUndo {
    type Owner = RepairOwner;
    const ENDS: design::results::Ends = design::results::Ends {
        owner_changed: design::results::OwnerChanged::Ends,
        disk_changed: design::results::DiskChanged::Ends,
        press: design::results::Press::Undo,
    };
    fn owner(&self) -> RepairOwner {
        match self {
            Self::Discard { owner, .. } | Self::Reload { owner, .. } => owner.clone(),
        }
    }
}

enum RepairFault {
    Refused(String),
    NotSaved(String),
}

impl Fault for RepairFault {
    fn severity(&self) -> Severity {
        match self {
            Self::Refused(_) => Severity::CannotRead,
            Self::NotSaved(_) => Severity::NotSaved,
        }
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "Save’s check and the disk give the parser’s and the system’s words"
    )]
    fn cause(&self) -> Sentence {
        match self {
            Self::Refused(words) => Sentence::outside(words.as_str())
                .unwrap_or(crate::sentence!("This note cannot be read.")),
            Self::NotSaved(words) => Sentence::outside(words.as_str())
                .unwrap_or(crate::sentence!("The note was not saved.")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepairAct {
    Undo,
}

pub struct Repair {
    pub path: String,
    campaign: Uuid,
    baseline: Revised<String>,
    draft: TextDraft,
    same: KeptCompare,
    undos: design::Results<RepairOwner, RepairUndo>,
    disk: Option<String>,
    failed: Option<(DraftKey, String)>,
}

impl Repair {
    pub fn open(campaign: &Campaign, path: &str) -> Result<Self, OpenError> {
        let file = crate::library::note_path(&campaign.path, path).map_err(OpenError::Words)?;
        let text = std::fs::read_to_string(file)
            .map_err(|error| OpenError::Unread(FileFault::read(path, &error)))?;
        Ok(Self::from_draft(
            campaign,
            path.into(),
            (text.clone(), text),
        ))
    }

    pub fn from_draft(
        campaign: &Campaign,
        path: String,
        (baseline, words): (String, String),
    ) -> Self {
        Self {
            path,
            campaign: campaign.id,
            baseline: Revised::new(baseline),
            draft: TextDraft::new(words),
            same: KeptCompare::default(),
            undos: design::Results::new(),
            disk: None,
            failed: None,
        }
    }

    pub fn snapshot(&self) -> Option<(&str, (&str, &str))> {
        self.dirty().then(|| {
            (
                self.path.as_str(),
                (self.baseline.as_str(), self.draft.as_str()),
            )
        })
    }

    fn owner(&self) -> RepairOwner {
        RepairOwner {
            campaign: self.campaign,
            path: self.path.clone(),
        }
    }

    pub fn entry_id(&self) -> Option<uuid::Uuid> {
        splat::content::Entry::parse(&self.path, &self.draft)
            .ok()
            .map(|e| e.id)
    }

    pub fn dirty(&self) -> bool {
        !self
            .draft
            .same_as(self.baseline.revision(), &self.baseline, &self.same)
    }

    fn failure(&self) -> Option<&str> {
        self.failed
            .as_ref()
            .filter(|(tried, _)| *tried == self.draft.key())
            .map(|(_, reason)| reason.as_str())
    }

    pub fn follow_disk(&mut self, campaign: &Campaign) {
        if let Ok(path) = crate::library::note_path(&campaign.path, &self.path)
            && let Ok(text) = std::fs::read_to_string(path)
            && text != *self.baseline
        {
            if self.dirty() {
                self.disk = Some(text);
            } else {
                self.baseline = Revised::new(text.clone());
                let _ = self.draft.replace(text);
                self.undos.disk_changed(|_| false);
                self.failed = None;
            }
        }
        if self
            .failed
            .as_ref()
            .is_some_and(|(tried, _)| *tried != self.draft.key())
        {
            self.failed = None;
        }
    }

    fn footer_lines<'f>(
        &self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, RepairAct>,
        problem: Option<&str>,
    ) {
        if self.disk.is_none() {
            let name = self
                .path
                .rsplit('/')
                .next()
                .unwrap_or(&self.path)
                .to_owned();
            if let Some(shown) = self.undos.get(&self.owner()) {
                messages.kept(shown.outcome(frame, |undo| match undo {
                    RepairUndo::Discard { .. } => KeptOutcome::Notice(
                        Notice::new(crate::design::outcome::discarded_draft(&name)),
                        UndoStep::of(Verb::Discard, name.clone()).pressed_as(RepairAct::Undo),
                    ),
                    RepairUndo::Reload { .. } => KeptOutcome::Notice(
                        Notice::new(crate::sentence!(
                            "Reloaded from disk. Your draft is kept until you edit."
                        )),
                        UndoStep::of(Verb::Reload, name.clone()).pressed_as(RepairAct::Undo),
                    ),
                }));
            }
            let fault = match (problem, self.failure()) {
                (Some(problem), _) => Some(RepairFault::Refused(problem.to_owned())),
                (None, Some(failure)) => Some(RepairFault::NotSaved(failure.to_owned())),
                (None, None) => None,
            };
            if let Some(fault) = &fault {
                messages.outcome(FaultMessage::new(fault));
            }
        }
    }

    fn choose(
        &mut self,
        texts: &super::texts::Texts,
        campaign: &Campaign,
        choice: design::DiskConflictChoice,
        disk: String,
        refused: bool,
    ) -> bool {
        self.baseline = Revised::new(disk);
        self.disk = None;
        match choice {
            design::DiskConflictChoice::Reload => {
                let draft = self.draft.replace(self.baseline.as_str());
                self.undos.record(RepairUndo::Reload {
                    owner: self.owner(),
                    draft,
                });
                self.failed = None;
                false
            }
            design::DiskConflictChoice::Overwrite if refused => {
                self.undos.owner_changed(&self.owner());
                false
            }
            design::DiskConflictChoice::Overwrite => self.save(texts, campaign),
        }
    }

    fn save(&mut self, texts: &super::texts::Texts, campaign: &Campaign) -> bool {
        let result = match refusal(campaign, &self.path, &self.draft) {
            (Some(reason), _) => Err(reason),
            (None, _) => texts.repair(campaign, &self.path, &self.baseline, &self.draft),
        };
        match result {
            Ok(_) => {
                self.baseline = Revised::new(self.draft.as_str().to_owned());
                self.undos.owner_changed(&self.owner());
                self.failed = None;
                true
            }
            Err(error) => {
                self.failed = Some((self.draft.key(), error));
                false
            }
        }
    }
}

pub struct RepairView {
    pub file: String,
    pub path: String,
    pub text: String,
    pub disk: Option<String>,
    pub problem: Option<String>,
    pub line: Option<usize>,
    pub dirty: bool,
    pub failed: bool,
}

impl Repair {
    pub fn view(&mut self, campaign: &Campaign) -> RepairView {
        self.follow_disk(campaign);
        let (problem, line) = refusal(campaign, &self.path, &self.draft);
        RepairView {
            file: std::path::Path::new(&self.path)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path: self.path.clone(),
            text: self.draft.as_str().to_owned(),
            disk: self.disk.clone(),
            problem,
            line,
            dirty: self.dirty(),
            failed: self.failure().is_some(),
        }
    }

    pub fn footer_plain(
        &self,
        campaign: &Campaign,
    ) -> Vec<design::outcome::plain::PlainLine<RepairAct>> {
        let (problem, _) = refusal(campaign, &self.path, &self.draft);
        let frame = design::outcome::PaneFrame::new();
        let mut messages = Messages::new();
        self.footer_lines(&frame, &mut messages, problem.as_deref());
        messages.into_plain()
    }

    pub fn set_text(&mut self, words: &str) {
        if self.draft.as_str() != words {
            let _ = self.draft.replace(words);
            self.undos.owner_changed(&self.owner());
            self.failed = None;
        }
    }

    pub fn press_save(&mut self, texts: &super::texts::Texts, campaign: &Campaign) -> bool {
        let (problem, _) = refusal(campaign, &self.path, &self.draft);
        problem.is_none() && self.dirty() && self.save(texts, campaign)
    }

    pub fn press_discard(&mut self) {
        let draft = self.draft.replace(self.baseline.as_str());
        self.undos.record(RepairUndo::Discard {
            owner: self.owner(),
            draft,
        });
        self.failed = None;
    }

    pub fn press_choice(
        &mut self,
        texts: &super::texts::Texts,
        campaign: &Campaign,
        choice: design::DiskConflictChoice,
    ) -> bool {
        let Some(disk) = self.disk.clone() else {
            return false;
        };
        let (problem, _) = refusal(campaign, &self.path, &self.draft);
        self.choose(texts, campaign, choice, disk, problem.is_some())
    }

    pub fn press_footer(&mut self, press: design::outcome::Press<RepairAct>) {
        let Some(ticket) = press.ticket else {
            return;
        };
        if let Some(undo) = self.undos.undo(&ticket, &self.campaign).take() {
            let _ = self.draft.replace(undo.draft());
            self.failed = None;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use crate::design::memo::Changed;
    use crate::design::save_row::{DraftState, Primary};

    fn campaign(root: &std::path::Path) -> Campaign {
        Campaign::local(uuid::Uuid::new_v4(), "Repair checks", root)
    }

    fn painted(repair: &mut Repair, campaign: &Campaign, other_owner: bool) -> (bool, String) {
        let view = repair.view(campaign);
        let mut state = DraftState::new(
            design::save_row::DraftOrigin::Saved,
            Changed::from(view.dirty),
            if other_owner {
                Primary::Elsewhere
            } else {
                Primary::Draft
            },
        )
        .locks_campaign();
        if let Some(problem) = &view.problem {
            state = state.check(design::save_row::Diagnosis::refused(problem.as_str()));
        }
        if view.failed {
            state = state.not_saved();
        }
        let mut words = format!("{}\n", state.word().words());
        if view.disk.is_none() {
            for line in repair.footer_plain(campaign) {
                words.push_str(&line.words);
                words.push('\n');
            }
        }
        (
            state.save_weight() == design::save_row::SaveWeight::Primary,
            words,
        )
    }

    fn show_with(repair: &mut Repair, campaign: &Campaign, other_owner: bool) -> bool {
        painted(repair, campaign, other_owner).0
    }

    fn show(repair: &mut Repair, campaign: &Campaign) {
        let _ = repair.view(campaign);
    }

    #[test]
    fn iter5_d_repair_keeps_bad_input_and_does_not_write_on_read() {
        let temp = tempfile::tempdir().unwrap();
        let campaign = campaign(temp.path());
        let path = temp.path().join("Broken.md");
        let header = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter\nsplat_name: Broken\n---\n",
            uuid::Uuid::new_v4()
        );
        for row in [
            "| Enemies |",
            "| Enemies | 1 | Goblin | | | | extra |",
            "| Enemies | 1 | | | | |",
            "| Enemies | 1 | [[Missing]] | | not a change | |",
        ] {
            let text = format!(
                "{header}\n| Side | Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- | --- |\n{row}\n"
            );
            std::fs::write(&path, &text).unwrap();
            let mut repair = Repair::open(&campaign, "Broken.md").unwrap();
            repair.draft.push_str("\nMy unsent text.\n");
            let draft = repair.draft.as_str().to_owned();
            show(&mut repair, &campaign);
            assert_eq!(repair.draft.as_str(), draft, "{row}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "{row}");
        }
        for value in ["[", "", "not-an-id"] {
            let text = format!("---\nsplat_schema: 2\nsplat_id: {value}\n---\n");
            std::fs::write(&path, &text).unwrap();
            let mut repair = Repair::open(&campaign, "Broken.md").unwrap();
            repair.draft.push_str("\nMy unsent text.\n");
            let draft = repair.draft.as_str().to_owned();
            assert!(
                !repair.save(&crate::world::texts::Texts::new(), &campaign),
                "{value}"
            );
            assert_eq!(repair.draft.as_str(), draft);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
        std::fs::write(&path, [0xff]).unwrap();
        match Repair::open(&campaign, "Broken.md") {
            Err(OpenError::Unread(fault)) => {
                assert_eq!(fault.kind, super::super::file_fault::Kind::NotText);
                assert_eq!(fault.path, "Broken.md");
            }
            other => panic!("AD2-open-kind: {:?}", other.err()),
        }
        assert_eq!(std::fs::read(&path).unwrap(), [0xff], "AD1-bytes");
    }

    #[test]
    fn iter5_d_repair_keeps_draft_when_source_disappears_and_recovers() {
        let temp = tempfile::tempdir().unwrap();
        let campaign = campaign(temp.path());
        let path = temp.path().join("Broken.md");
        let before = "---\nsplat_schema: 2\nsplat_id: [\n---\n";
        std::fs::write(&path, before).unwrap();
        let mut repair = Repair::open(&campaign, "Broken.md").unwrap();
        let draft = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Kept\n---\n\nMy unsent text.\n",
            uuid::Uuid::new_v4()
        );
        let (primary, words) = painted(&mut repair, &campaign, false);
        assert!(!primary, "FD3-clean");
        assert!(
            words.contains("Invalid")
                && !words.contains("No changes")
                && words.contains("Line 3 opens a list with [ that never closes."),
            "iter-24-FD2-unchanged-invalid\n{words}"
        );
        let _ = repair.draft.replace(format!("{before}\nStill broken.\n"));
        let (primary, words) = painted(&mut repair, &campaign, false);
        assert!(!primary, "FD3-invalid");
        assert!(
            words.contains("Invalid") && !words.contains("Unsaved"),
            "FF2-invalid\n{words}"
        );
        let _ = repair.draft.replace(draft.clone());
        let (primary, words) = painted(&mut repair, &campaign, false);
        assert!(primary, "FD3-changed");
        assert!(
            words.contains("Unsaved") && !words.contains("Invalid"),
            "FF2-changed\n{words}"
        );
        let other = splat::content::formats::fixture(
            "Fixture.md",
            &format!(
                "splat_id: {}\nsplat_kind: campaign\nsplat_name: Other\nsplat_namespace: other\n",
                uuid::Uuid::new_v4()
            ),
            "",
        )
        .unwrap();
        assert!(
            splat::content::Entry::parse("Broken.md", &other).is_ok(),
            "fixture parses"
        );
        std::fs::write(&path, &other).unwrap();
        assert!(
            !repair.press_save(&crate::world::texts::Texts::new(), &campaign)
                && std::fs::read_to_string(&path).unwrap() == other,
            "duplicate-repair-baseline: repair only the inspected bytes"
        );
        std::fs::write(&path, before).unwrap();
        let _ = repair.draft.replace(other.clone());
        for attempt in ["before", "after"] {
            let (primary, words) = painted(&mut repair, &campaign, false);
            assert!(!primary, "review-refused-primary-{attempt}");
            assert!(
                words.contains("Invalid")
                    && words.contains(OWNERSHIP)
                    && !words.contains("Unsaved"),
                "review-refused-state-{attempt}\n{words}"
            );
            assert!(
                !repair.save(&crate::world::texts::Texts::new(), &campaign),
                "review-refused-save-{attempt}"
            );
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                before,
                "review-refused-bytes-{attempt}"
            );
        }
        assert_eq!(repair.draft.as_str(), other);
        let _ = repair.draft.replace(draft.clone());
        assert!(
            !show_with(&mut repair, &campaign, true),
            "FD3-other-primary"
        );
        assert_eq!(repair.draft.as_str(), draft);
        let failed_save = |repair: &mut Repair, case: &str| {
            let expected = crate::world::texts::Texts::new()
                .repair(&campaign, "Broken.md", before, &draft)
                .unwrap_err();
            let (_, words) = painted(repair, &campaign, false);
            assert!(
                words.contains("Unsaved") && !words.contains("Not saved"),
                "recheck-{case}-before\n{words}"
            );
            assert!(
                !repair.save(&crate::world::texts::Texts::new(), &campaign),
                "recheck-{case}-save"
            );
            let (primary, words) = painted(repair, &campaign, false);
            assert!(!primary, "recheck-{case}-primary");
            assert!(
                words.contains("Not saved")
                    && words.contains(&expected)
                    && !words.contains("Unsaved"),
                "recheck-{case}-after: {expected}\n{words}"
            );
            let (_, words) = painted(repair, &campaign, false);
            assert!(words.contains("Not saved"), "recheck-{case}-kept\n{words}");
            expected
        };
        for moved in [true, false] {
            if moved {
                std::fs::rename(&path, temp.path().join("Moved.md")).unwrap();
            } else {
                std::fs::remove_file(&path).unwrap();
            }
            show(&mut repair, &campaign);
            assert_eq!(repair.draft.as_str(), draft);
            failed_save(&mut repair, if moved { "moved" } else { "missing" });
            assert!(!path.exists());
            assert_eq!(repair.draft.as_str(), draft);
            std::fs::write(&path, before).unwrap();
            let (_, words) = painted(&mut repair, &campaign, false);
            assert!(
                words.contains("Not saved"),
                "recheck-{moved}-file-back\n{words}"
            );
            repair.draft.push_str(" ");
            show(&mut repair, &campaign);
            let _ = repair.draft.replace(draft.clone());
        }
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions.clone()).unwrap();
        let reason = failed_save(&mut repair, "read-only");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            before,
            "recheck-read-only-bytes"
        );
        repair.draft.push_str("One more word.\n");
        let (primary, words) = painted(&mut repair, &campaign, false);
        assert!(
            words.contains("Unsaved") && !words.contains("Not saved") && !words.contains(&reason),
            "recheck-read-only-edit-ends\n{words}"
        );
        assert!(primary, "iter-24-D-read-only-key-primary");
        let _ = repair.draft.replace(draft.clone());
        let (_, words) = painted(&mut repair, &campaign, false);
        assert!(
            !words.contains("Not saved"),
            "recheck-read-only-stays-ended\n{words}"
        );
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&path, permissions.clone()).unwrap();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions.clone()).unwrap();
        let reason = failed_save(&mut repair, "reload");
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&path, permissions).unwrap();
        std::fs::write(&path, &draft).unwrap();
        show(&mut repair, &campaign);
        let disk = repair
            .disk
            .clone()
            .expect("the outside write shows the disk choices");
        assert!(!repair.choose(
            &crate::world::texts::Texts::new(),
            &campaign,
            design::DiskConflictChoice::Reload,
            disk,
            false
        ));
        assert_eq!(repair.draft.as_str(), draft);
        let (_, words) = painted(&mut repair, &campaign, false);
        assert!(
            words.contains("No changes")
                && !words.contains("Not saved")
                && !words.contains(&reason),
            "review-4-reload-equal-text\n{words}"
        );
        let mut outside = Repair {
            path: "../Outside.md".into(),
            campaign: campaign.id,
            baseline: Revised::new(before.to_owned()),
            draft: draft.clone().into(),
            same: KeptCompare::default(),
            undos: design::Results::new(),
            disk: None,
            failed: None,
        };
        let (primary, words) = painted(&mut outside, &campaign, false);
        assert!(
            !primary
                && words.contains("Invalid")
                && words.contains("Use a relative note path within the package."),
            "recheck-path\n{words}"
        );
        assert!(
            !outside.save(&crate::world::texts::Texts::new(), &campaign),
            "recheck-path-save"
        );
        assert!(
            !temp.path().parent().unwrap().join("Outside.md").exists(),
            "recheck-path-bytes"
        );
        assert!(repair.save(&crate::world::texts::Texts::new(), &campaign));
        assert!(!repair.dirty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), draft);
        let (primary, words) = painted(&mut repair, &campaign, false);
        assert!(
            !primary && words.contains("No changes") && !words.contains("Invalid"),
            "iter-24-FD2-unchanged-readable\n{words}"
        );
    }
}
