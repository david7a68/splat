//! Support that unit tests and GUI tests share.

#[path = "test_support/searches.rs"]
pub mod searches;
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

#[allow(clippy::disallowed_methods, reason = "make a fixture in a test folder")]
pub fn write_note_fixture(
    root: &std::path::Path,
    relative: &str,
    baseline: Option<&str>,
    text: &str,
) -> Result<splat::content::Entry, String> {
    crate::file_act::save_entry(root, relative, baseline, text).map(|(entry, _)| entry)
}
