//! Support that unit tests and GUI tests share.

use std::marker::PhantomData;

#[path = "test_support/sheets.rs"]
pub mod sheets;

use crate::persistence::Campaign;

/// Give an existing fixture folder its starting document. A missing folder stays missing.
pub fn with_document(campaign: Campaign) -> Campaign {
    if campaign.path.is_dir() && !campaign.path.join("Campaign.md").exists() {
        crate::content_workspace::CampaignDocument::new(&campaign)
            .unwrap()
            .save()
            .unwrap();
    }
    campaign
}

/// Keep the temporary folder alive for as long as the test uses the campaign.
pub fn temp_campaign(
    make: impl FnOnce(&std::path::Path) -> Campaign,
) -> (tempfile::TempDir, Campaign) {
    let dir = tempfile::tempdir().unwrap();
    let campaign = make(dir.path());
    (dir, campaign)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// How often frames reached the guard of the work.
    pub reached: usize,
    /// How often the work ran, counted inside it.
    pub work: usize,
}

impl Counts {
    fn since(self, earlier: Counts) -> Counts {
        Counts {
            reached: self.reached.saturating_sub(earlier.reached),
            work: self.work.saturating_sub(earlier.work),
        }
    }
}

/// The proof that work of the input's size runs only when its input changes.
pub struct CachedWork<S: ?Sized, F> {
    name: &'static str,
    read: F,
    start: Counts,
    subject: PhantomData<fn(&mut S)>,
}

impl<S: ?Sized, F: Fn(&mut S) -> Counts> CachedWork<S, F> {
    pub fn start(name: &'static str, subject: &mut S, read: F) -> Self {
        let start = read(subject);
        Self {
            name,
            read,
            start,
            subject: PhantomData,
        }
    }

    /// `shown`: the view shows the state under test.
    pub fn warm(&self, subject: &mut S, shown: bool, min_work: usize) -> Result<Counts, String> {
        let seen = (self.read)(subject).since(self.start);
        let name = self.name;
        if !shown {
            Err(format!(
                "{name}: the view does not show the state under test ({seen:?})"
            ))
        } else if seen.reached == 0 {
            Err(format!("{name}: no frame reached the seam ({seen:?})"))
        } else if seen.work < min_work {
            Err(format!(
                "{name}: the work ran {} times, at least {min_work} expected",
                seen.work
            ))
        } else {
            Ok(seen)
        }
    }

    /// `frames` changes no input, and says whether the view still shows the state under test.
    pub fn steady(
        &self,
        subject: &mut S,
        frames: impl FnOnce(&mut S) -> bool,
    ) -> Result<Counts, String> {
        let before = (self.read)(subject);
        let shown = frames(subject);
        let seen = (self.read)(subject).since(before);
        let name = self.name;
        if !shown {
            Err(format!(
                "{name}: the unchanged frames lost the state under test ({seen:?})"
            ))
        } else if seen.reached == 0 {
            Err(format!(
                "{name}: the unchanged frames did not reach the seam, so they prove nothing ({seen:?})"
            ))
        } else if seen.work > 0 {
            Err(format!(
                "{name}: unchanged frames did the work {} times; it belongs behind the cache",
                seen.work
            ))
        } else {
            Ok(seen)
        }
    }

    /// `edit` changes the input, and says whether the view shows the right result.
    pub fn refresh(
        &self,
        subject: &mut S,
        min_work: usize,
        edit: impl FnOnce(&mut S) -> bool,
    ) -> Result<Counts, String> {
        let before = (self.read)(subject);
        let right = edit(subject);
        let seen = (self.read)(subject).since(before);
        let name = self.name;
        if !right {
            Err(format!(
                "{name}: after the edit the view does not show the new result ({seen:?})"
            ))
        } else if seen.work < min_work {
            Err(format!(
                "{name}: the edit did not refresh: the work ran {} times, at least {min_work} expected",
                seen.work
            ))
        } else {
            Ok(seen)
        }
    }
}

#[allow(clippy::disallowed_methods, reason = "make a fixture in a test folder")]
pub fn write_note_fixture(
    root: &std::path::Path,
    relative: &str,
    baseline: Option<&str>,
    text: &str,
) -> Result<splat::content::Entry, String> {
    crate::file_act::save_entry(root, relative, baseline, text).map(|(entry, _)| entry)
}
