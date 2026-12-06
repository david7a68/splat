//! Images the DM pastes or drops into a note: where a new one goes, its free name, its whole
//! write, and the check its Undo makes before it removes the file. Splat reads Obsidian's own
//! setting for the place (`attachmentFolderPath` in the vault's `.obsidian/app.json`), so an
//! image lands where Obsidian would put it, as long as Splat can show it there: a place outside
//! the campaign (and outside the note's own folder) is never used, as Splat reads only images in
//! the campaign. Nothing here runs on a frame: each call is one act of the DM's.
use super::file_fault::FileFault;
use splat::content::art::FORMATS;
use splat_campaign::file_batch as batch;
use std::io;
use std::path::{Component, Path, PathBuf};

/// The vault that holds the campaign: the campaign's folder or the nearest folder above it with
/// Obsidian's settings (`.obsidian`).
fn vault_of(campaign_root: &Path) -> Option<&Path> {
    campaign_root
        .ancestors()
        .find(|folder| folder.join(".obsidian").is_dir())
}

/// Where Obsidian puts a new attachment, as its setting says.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Setting {
    /// No folder named (the setting is unset, unreadable, or `/`): the vault's own folder.
    VaultRoot,
    /// `./` or `./Folder`: the note's folder, or a folder under it.
    BesideNote(PathBuf),
    /// `Folder/Sub`: one folder of the vault.
    Folder(PathBuf),
}

/// The vault's attachment setting (`attachmentFolderPath`), read now.
fn setting(vault: &Path) -> Setting {
    #[allow(
        clippy::disallowed_methods,
        reason = "reads Obsidian's settings, which Splat never writes"
    )]
    let text = std::fs::read_to_string(vault.join(".obsidian").join("app.json"));
    let value = text
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|json| {
            json.get("attachmentFolderPath")
                .and_then(|value| value.as_str())
                .map(str::to_owned)
        })
        .unwrap_or_default();
    let value = value.trim().trim_end_matches('/');
    if value.is_empty() {
        Setting::VaultRoot
    } else if value == "." {
        Setting::BesideNote(PathBuf::new())
    } else if let Some(under) = value.strip_prefix("./") {
        Setting::BesideNote(PathBuf::from(under))
    } else {
        Setting::Folder(PathBuf::from(value.trim_start_matches('/')))
    }
}

/// Whether `relative` stays under the folder it is joined to: no `..`, no root, no prefix.
fn stays_under(relative: &Path) -> bool {
    relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
}

/// The folder a new image for the note at `note` (its file) goes in: Obsidian's attachment
/// folder for the campaign's vault when Splat can show an image there (inside the campaign, or
/// inside the note's own folder), else the note's own folder.
pub fn folder_for(campaign_root: &Path, note: &Path) -> PathBuf {
    let beside = note.parent().unwrap_or(campaign_root).to_path_buf();
    let Some(vault) = vault_of(campaign_root) else {
        return beside;
    };
    let wanted = match setting(vault) {
        Setting::VaultRoot => vault.to_path_buf(),
        Setting::BesideNote(under) if stays_under(&under) => beside.join(under),
        Setting::Folder(folder) if stays_under(&folder) => vault.join(folder),
        Setting::BesideNote(_) | Setting::Folder(_) => return beside,
    };
    if wanted.starts_with(campaign_root) || wanted.starts_with(&beside) {
        wanted
    } else {
        beside
    }
}

/// The one folder outside the campaign where the vault keeps its attachments, when there is one:
/// the campaign is a folder inside a vault, and Obsidian's setting names the vault's folder or
/// one of its folders that is not in the campaign. An image there does not show in Splat
/// (`Images::outside`).
pub fn vault_attachments(campaign_root: &Path) -> Option<PathBuf> {
    let vault = vault_of(campaign_root)?;
    let folder = match setting(vault) {
        Setting::VaultRoot => vault.to_path_buf(),
        Setting::Folder(folder) if stays_under(&folder) => vault.join(folder),
        Setting::BesideNote(_) | Setting::Folder(_) => return None,
    };
    (!folder.starts_with(campaign_root)).then_some(folder)
}

/// The extension Splat writes for an image file of this extension, in lower case, when Splat
/// shows that kind (`FORMATS`).
pub fn shown_extension(extension: &str) -> Option<String> {
    let extension = extension.to_lowercase();
    FORMATS.contains(&extension.as_str()).then_some(extension)
}

/// The words for an image Splat does not show, by what it is (`PNG`, `a .gif file`).
pub fn not_shown(kind: &str) -> String {
    format!("Splat shows PNG, JPEG and WebP images. This is {kind}, so nothing was added.")
}

/// An image file Splat saved, as it saved it: what its Undo checks before it removes the file.
/// Only `save` makes one, from the bytes it wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MadeImage {
    /// The file's name (`Pasted image 20261206153000.png`).
    pub name: String,
    pub path: PathBuf,
    print: batch::Print,
}

/// A new image file holding `bytes` in `folder`, named `stem.extension`, or `stem 1.extension`
/// and on while that name is `taken` (another image of the campaign has it, so an embed by the
/// name would find two) or a file of the folder has it. Written whole: a temporary file, then a
/// rename that never replaces a file.
pub fn save(
    folder: &Path,
    stem: &str,
    extension: &str,
    bytes: &[u8],
    taken: impl Fn(&str) -> bool,
) -> Result<MadeImage, String> {
    let failed = |path: &Path, error: &io::Error| FileFault::write(path, error).message();
    std::fs::create_dir_all(folder).map_err(|error| failed(folder, &error))?;
    let stem = stem.trim();
    for count in 0..1000 {
        let name = match count {
            0 => format!("{stem}.{extension}"),
            count => format!("{stem} {count}.{extension}"),
        };
        if taken(&name) {
            continue;
        }
        let path = folder.join(&name);
        match batch::create(&path, bytes) {
            Ok(()) => {
                return Ok(MadeImage {
                    name,
                    path,
                    print: batch::Print::of(bytes),
                });
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(failed(&path, &error)),
        }
    }
    Err(format!(
        "Splat found no free name for “{stem}.{extension}” in {}.",
        folder.display()
    ))
}

/// Why a saved image is not as Splat saved it, in the DM's words.
fn changed(made: &MadeImage) -> String {
    format!(
        "“{}” changed or moved since Splat saved it, so it stays.",
        made.name
    )
}

/// Whether the saved image still holds the bytes Splat wrote: the check before its Undo acts.
/// It reads and changes nothing else.
pub fn unchanged(made: &MadeImage) -> Result<(), String> {
    match std::fs::read(&made.path) {
        Ok(bytes) if batch::Print::of(&bytes) == made.print => Ok(()),
        _ => Err(changed(made)),
    }
}

/// Undo of a saved image (or the take-back of one whose embed did not go in): the file goes only
/// while it holds the bytes Splat wrote; else it stays, and the reason says why.
pub fn unmake(made: &MadeImage) -> Result<(), String> {
    match batch::remove_seen(&made.path, &made.print).forget_own(batch::OwnFile::Undone) {
        batch::Written::Done(()) | batch::Written::Unsynced((), _) => Ok(()),
        batch::Written::Refused(batch::Refusal::Changed) => Err(changed(made)),
        other => Err(other
            .words(&made.path)
            .unwrap_or_else(|| format!("“{}” could not be removed.", made.name))),
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use std::fs;

    fn app_json(vault: &Path, folder: Option<&str>) {
        fs::create_dir_all(vault.join(".obsidian")).unwrap();
        let text = match folder {
            Some(folder) => format!("{{\"attachmentFolderPath\": \"{folder}\"}}"),
            None => "{}".to_owned(),
        };
        fs::write(vault.join(".obsidian/app.json"), text).unwrap();
    }

    /// Obsidian's setting picks the folder while Splat can show an image there; a place outside
    /// the campaign, or a setting that leaves the vault, gives the note's own folder.
    #[test]
    fn an_image_goes_where_obsidian_puts_it_while_splat_can_show_it() {
        let temp = tempfile::tempdir().unwrap();
        let vault = temp.path();
        let campaign = vault.join("Campaign");
        let note = campaign.join("World/Places/Ford.md");
        let beside = campaign.join("World/Places");
        // No vault: beside the note.
        assert_eq!(folder_for(&campaign, &note), beside);
        // The campaign is the vault.
        app_json(&campaign, Some("Attachments"));
        assert_eq!(folder_for(&campaign, &note), campaign.join("Attachments"));
        app_json(&campaign, Some("./"));
        assert_eq!(folder_for(&campaign, &note), beside);
        app_json(&campaign, Some("./images"));
        assert_eq!(folder_for(&campaign, &note), beside.join("images"));
        app_json(&campaign, None);
        assert_eq!(folder_for(&campaign, &note), campaign);
        app_json(&campaign, Some("../Elsewhere"));
        assert_eq!(folder_for(&campaign, &note), beside);
        assert_eq!(vault_attachments(&campaign), None);
        // The campaign is a folder of a larger vault.
        fs::remove_dir_all(campaign.join(".obsidian")).unwrap();
        app_json(vault, None);
        assert_eq!(folder_for(&campaign, &note), beside, "the vault's own folder");
        assert_eq!(vault_attachments(&campaign), Some(vault.to_path_buf()));
        app_json(vault, Some("Campaign/Art"));
        assert_eq!(folder_for(&campaign, &note), campaign.join("Art"));
        assert_eq!(vault_attachments(&campaign), None);
        app_json(vault, Some("Shared"));
        assert_eq!(folder_for(&campaign, &note), beside);
        assert_eq!(vault_attachments(&campaign), Some(vault.join("Shared")));
    }

    /// A save takes a name no image of the campaign has and no file of the folder has; its Undo
    /// removes the file only while it holds the saved bytes.
    #[test]
    fn a_saved_image_has_a_free_name_and_its_undo_keeps_a_changed_file() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("Art");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("map.png"), b"theirs").unwrap();
        let taken = |name: &str| name == "map 1.png";
        let made = save(&folder, "map", "png", b"ours", taken).unwrap();
        assert_eq!(made.name, "map 2.png");
        assert_eq!(fs::read(folder.join("map.png")).unwrap(), b"theirs");
        assert_eq!(fs::read(&made.path).unwrap(), b"ours");
        assert_eq!(unchanged(&made), Ok(()));
        // An outside change: the Undo keeps the file and says why.
        fs::write(&made.path, b"edited").unwrap();
        let kept = "“map 2.png” changed or moved since Splat saved it, so it stays.";
        assert_eq!(unchanged(&made), Err(kept.to_owned()));
        assert_eq!(unmake(&made), Err(kept.to_owned()));
        assert_eq!(fs::read(&made.path).unwrap(), b"edited");
        fs::write(&made.path, b"ours").unwrap();
        assert_eq!(unmake(&made), Ok(()));
        assert!(!made.path.exists());
        assert_eq!(shown_extension("PNG").as_deref(), Some("png"));
        assert_eq!(shown_extension("gif"), None);
    }
}
