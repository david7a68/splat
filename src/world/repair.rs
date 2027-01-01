//! The source editor of a note that Splat cannot read.
use crate::content_workspace::repair_problem_in;
use crate::design::{memo::Revision, text_draft::TextDraft};
use crate::persistence::Campaign;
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

/// A choice belongs to both sides of one comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Review(Revision, Revision);

enum File {
    Current,
    Changed(TextDraft),
    ReadFailed(String),
    SaveFailed(String),
}

pub struct Repair {
    pub path: String,
    pub draft: TextDraft,
    baseline: String,
    file: File,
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
            file: File::Current,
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
        let text = match super::file_fault::read_campaign_note(campaign, &self.path) {
            Ok(text) => text,
            Err(why) => {
                self.file = File::ReadFailed(why);
                return;
            }
        };
        if !self.dirty() {
            self.set_text(&text);
        } else if text == self.baseline && matches!(self.file, File::SaveFailed(_)) {
            // Reading the same file again says nothing about the failed write.
            return;
        } else if text != self.baseline && text != self.draft.as_str() {
            if !matches!(&self.file, File::Changed(disk) if disk.same_words(&text)) {
                self.file = File::Changed(TextDraft::new(text));
            }
            return;
        }
        self.baseline = text;
        self.file = File::Current;
    }

    pub fn failed(&self) -> Option<&str> {
        match &self.file {
            File::ReadFailed(why) | File::SaveFailed(why) => Some(why),
            _ => None,
        }
    }

    pub fn comparison(&self) -> Option<(Review, &str)> {
        let File::Changed(disk) = &self.file else {
            return None;
        };
        Some((
            Review(self.draft.revision(), disk.revision()),
            disk.as_str(),
        ))
    }

    /// A normal Save or Discard cannot choose a side. A choice must still match
    /// after a fresh read, even when the draft is too broken to write.
    fn accepts(&mut self, campaign: &Campaign, review: Option<Review>) -> bool {
        let Some(review) = review else {
            return self.comparison().is_none();
        };
        self.follow_disk(campaign);
        self.comparison().is_some_and(|(shown, _)| shown == review)
    }

    pub fn set_text(&mut self, words: &str) -> bool {
        if self.draft.same_words(words) {
            return false;
        }
        let _ = self.draft.replace(words);
        if self.failed().is_some() {
            self.file = File::Current;
        }
        true
    }

    /// Undo and recovery carry the same pair of original file and unsaved words.
    pub fn reload(
        &mut self,
        campaign: &Campaign,
        review: Option<Review>,
    ) -> Option<(String, String)> {
        if !self.dirty() || !self.accepts(campaign, review) {
            return None;
        }
        let original = match std::mem::replace(&mut self.file, File::Current) {
            File::Changed(disk) => std::mem::replace(&mut self.baseline, disk.into_string()),
            _ => self.baseline.clone(),
        };
        Some((original, self.draft.replace(self.baseline.as_str())))
    }

    /// After a confirmed overwrite, a draft that is still wrong goes back to
    /// the editor with the reviewed version as its baseline.
    pub fn save(
        &mut self,
        texts: &super::texts::Texts,
        campaign: &Campaign,
        review: Option<Review>,
    ) -> bool {
        if !self.accepts(campaign, review) {
            return false;
        }
        if matches!(self.file, File::Changed(_))
            && let Err(why) = splat_campaign::history::keep_first(&campaign.path.join(&self.path))
        {
            self.file = File::SaveFailed(why);
            return false;
        }
        if let File::Changed(disk) = std::mem::replace(&mut self.file, File::Current) {
            self.baseline = disk.into_string();
        }
        if refusal(campaign, &self.path, &self.draft).0.is_some() || !self.dirty() {
            return false;
        }
        match texts.repair(campaign, &self.path, &self.baseline, self.draft.as_str()) {
            Ok(_) => {
                self.baseline = self.draft.as_str().to_owned();
                true
            }
            Err(why) => {
                self.follow_disk(campaign);
                if matches!(self.file, File::Current) && self.dirty() {
                    self.file = File::SaveFailed(why);
                }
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
        assert!(!repair.save(
            &Texts::default(),
            campaign,
            repair.comparison().map(|(review, _)| review)
        ));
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
        assert!(!repair.save(&texts, &campaign, None));
        assert!(repair.failed().is_some() && !path.exists());
        assert_eq!(repair.draft.as_str(), words);

        std::fs::write(&path, BROKEN).unwrap();
        repair.follow_disk(&campaign);
        assert_eq!(repair.failed(), None, "the missing file returned");
        assert!(repair.dirty());

        let outside = format!("{BROKEN}An outside edit.\n");
        std::fs::write(&path, &outside).unwrap();
        assert!(
            !repair.save(&texts, &campaign, None),
            "the DM did not see these words"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
        assert_eq!(
            repair.comparison().map(|(_, disk)| disk),
            Some(outside.as_str())
        );

        // Neither choice covers a second sync, even before the next scan.
        let review = repair.comparison().unwrap().0;
        let newer = format!("{outside}A second sync.\n");
        std::fs::write(&path, &newer).unwrap();
        let _ = repair.reload(&campaign, Some(review));
        assert_eq!(
            repair.draft.as_str(),
            words,
            "Use disk must check the comparison"
        );
        assert_eq!(
            repair.comparison().map(|(_, disk)| disk),
            Some(newer.as_str())
        );
        assert!(
            !repair.save(&texts, &campaign, Some(review)),
            "the old confirmation expired"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), newer);

        let review = repair.comparison().unwrap().0;
        std::fs::remove_file(&path).unwrap();
        let _ = repair.reload(&campaign, Some(review));
        assert!(repair.failed().is_some() && !path.exists());
        assert_eq!(repair.draft.as_str(), words);
        std::fs::write(&path, &outside).unwrap();
        repair.follow_disk(&campaign);
        let review = repair.comparison().unwrap().0;
        assert_eq!(
            repair.reload(&campaign, Some(review)),
            Some((BROKEN.into(), words.clone()))
        );
        assert_eq!(repair.draft.as_str(), outside);
        assert!(!repair.dirty());

        repair.set_text(&words);
        std::fs::write(&path, BROKEN).unwrap();
        repair.follow_disk(&campaign);
        assert_eq!(repair.draft.as_str(), words);
        assert!(
            !repair.save(&texts, &campaign, None),
            "the DM did not choose"
        );
        refused(&mut repair, &campaign, &format!("{BROKEN}More."), "Line 3");
        assert!(
            repair.comparison().is_none(),
            "the editor shows, with the reason"
        );
        repair.set_text(&words);
        let writable = std::fs::metadata(&path).unwrap().permissions();
        let mut locked = writable.clone();
        locked.set_readonly(true);
        std::fs::set_permissions(&path, locked).unwrap();
        assert!(!repair.save(&texts, &campaign, None));
        let why = repair.failed().unwrap().to_owned();
        assert!(why.contains("read only"), "{why}");
        repair.follow_disk(&campaign);
        assert_eq!(
            repair.failed(),
            Some(why.as_str()),
            "the same repair still needs a retry"
        );
        assert_eq!(repair.draft.as_str(), words);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), BROKEN);
        std::fs::set_permissions(&path, writable).unwrap();
        assert!(repair.save(&texts, &campaign, None));
        assert_eq!(repair.failed(), None);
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
        assert!(repair.comparison().is_none());
        std::fs::remove_file(manifest).unwrap();
        repair.follow_disk(&campaign);
        assert!(!repair.dirty());
    }
}
