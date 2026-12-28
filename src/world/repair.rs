//! The source editor of a note that Splat cannot read.
use crate::content_workspace::repair_problem_in;
use crate::{design::text_draft::TextDraft, persistence::Campaign};
use uuid::Uuid;

/// Why the draft cannot be saved, and the line of the fault.
pub fn refusal(
    campaign: &Campaign,
    path: &str,
    draft: &TextDraft,
) -> (Option<String>, Option<usize>) {
    static REFUSALS: splat::memo::Memo<(Option<String>, Option<usize>)> =
        splat::memo::Memo::new(64);
    let key = draft.key().to_bytes();
    REFUSALS.get_or(&[campaign.id.as_bytes(), path.as_bytes(), &key], || {
        if let Some(rule) = crate::library::note_path_rule(path) {
            return (Some(rule.into()), None);
        }
        match splat::content::Entry::parse(path, draft.as_str()) {
            Ok(entry)
                if entry.kind == "package"
                    || (entry.kind == "campaign" && entry.id != campaign.id) =>
            {
                (Some(OWNERSHIP.into()), None)
            }
            Ok(_) => (None, None),
            Err(_) => repair_problem_in(path, draft.as_str(), Some(campaign.id)),
        }
    })
}

pub const OWNERSHIP: &str = "Keep campaign ownership consistent with settings.";

pub struct Repair {
    pub path: String,
    pub draft: TextDraft,
    pub baseline: String,
    /// The file’s words now, when they changed under the draft.
    pub disk: Option<String>,
    /// Why the last save of these words failed.
    pub failed: Option<String>,
}

impl Repair {
    pub fn open(campaign: &Campaign, path: &str) -> Result<Self, String> {
        let text = super::file_fault::read_campaign_note(campaign, path)?;
        Ok(Self::from_draft(path.into(), (text.clone(), text)))
    }

    pub fn from_draft(path: String, (baseline, words): (String, String)) -> Self {
        Self {
            path,
            draft: TextDraft::new(words),
            baseline,
            disk: None,
            failed: None,
        }
    }

    pub fn snapshot(&self) -> Option<(&str, (&str, &str))> {
        self.dirty()
            .then(|| (self.path.as_str(), (&*self.baseline, self.draft.as_str())))
    }

    pub fn entry_id(&self) -> Option<Uuid> {
        let entry = splat::content::Entry::parse(&self.path, self.draft.as_str());
        entry.ok().map(|entry| entry.id)
    }

    pub fn dirty(&self) -> bool {
        self.draft.as_str() != self.baseline
    }

    /// Reads the file again: a clean draft takes its words, and unsaved words wait for a choice.
    pub fn follow_disk(&mut self, campaign: &Campaign) {
        if let Ok(text) = super::file_fault::read_campaign_note(campaign, &self.path) {
            if text == self.baseline || self.draft.as_str() == text {
                self.baseline = text;
                self.disk = None;
            } else if self.dirty() {
                self.disk = Some(text);
            } else {
                self.set_text(&text);
                self.baseline = text;
            }
        }
    }

    pub fn set_text(&mut self, words: &str) {
        if self.draft.as_str() != words {
            let _ = self.draft.replace(words);
            self.failed = None;
        }
    }

    /// Takes the file’s words in place of the draft, and gives the draft back.
    pub fn reload(&mut self) -> String {
        if let Some(disk) = self.disk.take() {
            self.baseline = disk;
        }
        self.failed = None;
        self.draft.replace(self.baseline.as_str())
    }

    /// Saves the draft over the file that the DM saw. After `overwrite`, a draft that is still
    /// wrong is back in the editor, which says why.
    pub fn save(
        &mut self,
        texts: &super::texts::Texts,
        campaign: &Campaign,
        overwrite: bool,
    ) -> bool {
        if overwrite && let Some(disk) = self.disk.take() {
            self.baseline = disk;
        }
        if self.disk.is_some() {
            return false;
        }
        if refusal(campaign, &self.path, &self.draft).0.is_some() || !self.dirty() {
            return false;
        }
        match texts.repair(campaign, &self.path, &self.baseline, self.draft.as_str()) {
            Ok(_) => {
                self.baseline = self.draft.as_str().to_owned();
                self.failed = None;
                true
            }
            Err(why) => {
                self.failed = Some(why);
                self.follow_disk(campaign);
                false
            }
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
    use crate::world::texts::Texts;

    const BROKEN: &str = "---\nsplat_schema: 2\nsplat_id: [\n---\n";

    fn campaign(root: &std::path::Path) -> Campaign {
        Campaign::local(Uuid::new_v4(), "Repair checks", root)
    }

    fn note(id: Uuid, kind: &str, body: &str) -> String {
        format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: {kind}\nsplat_name: Kept\n---\n{body}"
        )
    }

    /// Tries to save words that Splat must refuse: the file and the draft stay as they were.
    fn refused(repair: &mut Repair, campaign: &Campaign, words: &str, why: &str) {
        repair.set_text(words);
        let file = campaign.path.join(&repair.path);
        let before = std::fs::read(&file).ok();
        let problem = refusal(campaign, &repair.path, &repair.draft).0;
        let problem = problem.unwrap_or_else(|| panic!("no refusal of {words}"));
        assert!(problem.contains(why), "{problem}");
        assert!(!repair.save(&Texts::default(), campaign, true));
        assert_eq!(repair.draft.as_str(), words);
        assert_eq!(std::fs::read(&file).ok(), before);
    }

    #[test]
    fn a_note_that_is_still_wrong_is_not_written() {
        let temp = tempfile::tempdir().unwrap();
        let campaign = campaign(temp.path());
        let path = temp.path().join("Broken.md");
        let cases = [
            (
                BROKEN.to_owned(),
                "Line 3 opens a list with [ that never closes. Add ] at its end.",
            ),
            ("---\nsplat_schema: 2\nsplat_id: \n---\n".into(), ""),
            (
                "---\nsplat_schema: 2\nsplat_id: not-an-id\n---\n".into(),
                "",
            ),
            // A damaged manifest still identifies its campaign.
            (note(campaign.id, "campaign", "splat_namespace: other"), ""),
        ];
        for (text, why) in cases {
            std::fs::write(&path, &text).unwrap();
            let mut repair = Repair::open(&campaign, "Broken.md").unwrap();
            assert!(!repair.dirty());
            let words = format!("{text}\nMy unsent text.\n");
            refused(&mut repair, &campaign, &words, why);
        }
        let other = splat::content::formats::fixture(
            "Fixture.md",
            &format!(
                "splat_id: {}\nsplat_kind: campaign\nsplat_name: Other\nsplat_namespace: other\n",
                Uuid::new_v4()
            ),
            "",
        )
        .unwrap();
        let mut repair = Repair::open(&campaign, "Broken.md").unwrap();
        refused(&mut repair, &campaign, &other, OWNERSHIP);
        let mut outside =
            Repair::from_draft("../Outside.md".into(), (BROKEN.into(), BROKEN.into()));
        let rule = "Use a relative note path within the package.";
        refused(
            &mut outside,
            &campaign,
            &note(Uuid::new_v4(), "world", ""),
            rule,
        );

        std::fs::write(&path, [0xff]).unwrap();
        match Repair::open(&campaign, "Broken.md") {
            Err(why) => assert!(why.contains("Broken.md"), "{why}"),
            Ok(_) => panic!("the file is not text"),
        }
        assert_eq!(std::fs::read(&path).unwrap(), [0xff]);

        let foreign = note(Uuid::new_v4(), "campaign", "splat_namespace: other");
        std::fs::write(&path, &foreign).unwrap();
        assert!(
            Repair::open(&campaign, "Broken.md")
                .is_err_and(|why| why.contains("Broken.md belongs to another campaign"))
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), foreign);
    }

    #[test]
    fn a_repair_keeps_its_words_through_outside_changes() {
        let temp = tempfile::tempdir().unwrap();
        let campaign = campaign(temp.path());
        let texts = Texts::default();
        let path = temp.path().join("Broken.md");
        std::fs::write(&path, BROKEN).unwrap();
        let mut repair = Repair::open(&campaign, "Broken.md").unwrap();
        let words = note(Uuid::new_v4(), "world", "\nMy unsent text.\n");
        repair.set_text(&words);

        std::fs::remove_file(&path).unwrap();
        assert!(!repair.save(&texts, &campaign, false));
        assert!(repair.failed.is_some() && !path.exists());
        assert_eq!(repair.draft.as_str(), words);

        let outside = format!("{BROKEN}An outside edit.\n");
        std::fs::write(&path, &outside).unwrap();
        assert!(
            !repair.save(&texts, &campaign, false),
            "the DM did not see these words"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
        assert_eq!(repair.disk.as_deref(), Some(outside.as_str()));
        assert_eq!(repair.reload(), words);
        assert_eq!(repair.draft.as_str(), outside);
        assert!(!repair.dirty());

        repair.set_text(&words);
        std::fs::write(&path, BROKEN).unwrap();
        repair.follow_disk(&campaign);
        assert_eq!(repair.draft.as_str(), words);
        assert!(
            !repair.save(&texts, &campaign, false),
            "the DM did not choose"
        );
        refused(&mut repair, &campaign, &format!("{BROKEN}More."), "Line 3");
        assert_eq!(repair.disk, None, "the editor shows, with the reason");
        repair.set_text(&words);
        assert!(repair.save(&texts, &campaign, false));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), words);
        assert!(!repair.dirty() && repair.snapshot().is_none());

        let folder = temp.path().join("Other");
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("Broken.md");
        std::fs::write(&file, BROKEN).unwrap();
        let open = || Repair::open(&campaign, "Other/Broken.md");
        let mut repair = open().unwrap();
        let manifest = folder.join("Campaign.md");
        let other = crate::library::note_text("Other", "campaign", Some("other"));
        std::fs::write(&manifest, other).unwrap();
        std::fs::write(&file, &outside).unwrap();
        repair.follow_disk(&campaign);
        assert_eq!(repair.draft.as_str(), BROKEN);
        assert!(open().is_err_and(|why| why.contains("Other/Broken.md")));
        repair.set_text(&words);
        std::fs::write(&file, &words).unwrap();
        repair.follow_disk(&campaign);
        assert!(
            repair.dirty(),
            "another campaign cannot confirm this repair"
        );
        assert!(repair.disk.is_none());
        std::fs::remove_file(manifest).unwrap();
        repair.follow_disk(&campaign);
        assert!(!repair.dirty());
    }
}
