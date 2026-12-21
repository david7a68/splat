use super::{EntitySnapshot, Source, VERSION};
use image::{DynamicImage, ImageFormat, ImageReader, Limits, imageops::FilterType};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;
const MAX_CACHE: u64 = 32 * 1024 * 1024;
const PORTRAIT_SIZE: u32 = 512;
const MAX_PORTRAIT_SIDE: u32 = 8192;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cached<S> {
    version: u32,
    source: S,
}
#[derive(Clone)]
pub struct Cache {
    root: PathBuf,
}
impl Cache {
    pub fn user() -> Result<Self, String> {
        let dirs = directories::ProjectDirs::from("", "", "splat")
            .ok_or("Could not locate local application data.")?;
        Ok(Self::at(dirs.data_local_dir().join("characters")))
    }
    pub fn at(root: PathBuf) -> Self {
        Self { root }
    }
    pub fn directory(&self, campaign: Uuid, remote: &str) -> Result<PathBuf, String> {
        valid_id(remote)?;
        Ok(self.root.join(campaign.to_string()).join(remote))
    }
    pub fn path(&self, campaign: Uuid, remote: &str, character: &str) -> Result<PathBuf, String> {
        valid_id(character)?;
        Ok(self
            .directory(campaign, remote)?
            .join(format!("{character}.json")))
    }
    pub fn save(&self, campaign: Uuid, record: &EntitySnapshot) -> Result<PathBuf, String> {
        record.validate()?;
        let source = &record.source;
        let path = self.path(campaign, &source.campaign_id, &source.character_id)?;
        let bytes = serde_json::to_vec_pretty(&Cached {
            version: VERSION,
            source,
        })
        .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_CACHE {
            return Err("The character cache record is too large.".into());
        }
        if path.exists() {
            read(&path, &source.campaign_id, &source.character_id)?;
        }
        store(&path, &bytes)?;
        Ok(path)
    }
    pub fn save_roster(&self, campaign: Uuid, remote: &str, ids: &[String]) -> Result<(), String> {
        for id in ids {
            valid_id(id)?;
        }
        let dir = self.directory(campaign, remote)?;
        store(
            &dir.join("roster-index"),
            &serde_json::to_vec(ids).map_err(|e| e.to_string())?,
        )
    }
    pub fn portrait_path(
        &self,
        campaign: Uuid,
        remote: &str,
        character: &str,
        url: &str,
    ) -> Result<PathBuf, String> {
        valid_id(character)?;
        let address = url.split('?').next().unwrap_or(url);
        let hash = Sha256::digest(address.as_bytes());
        let name: String = hash[..8].iter().map(|b| format!("{b:02x}")).collect();
        Ok(self
            .directory(campaign, remote)?
            .join(format!("{character}-{name}.png")))
    }
    pub fn find_portrait(&self, campaign: Uuid, remote: &str, character: &str) -> Option<PathBuf> {
        valid_id(character).ok()?;
        Self::portraits(&self.directory(campaign, remote).ok()?, character)
            .ok()?
            .next()
    }
    fn portraits(
        dir: &Path,
        character: &str,
    ) -> Result<impl Iterator<Item = PathBuf> + use<>, String> {
        let prefix = format!("{character}-");
        Ok(fs::read_dir(dir)
            .map_err(|e| e.to_string())?
            .flatten()
            .filter_map(move |item| {
                let file = item.file_name();
                let name = file.to_str()?;
                (name.starts_with(&prefix) && name.ends_with(".png")).then(|| item.path())
            }))
    }
    #[allow(
        clippy::disallowed_methods,
        reason = "the character cache is in the user cache folder, outside every campaign"
    )]
    pub fn save_portrait(
        &self,
        campaign: Uuid,
        remote: &str,
        character: &str,
        url: &str,
        bytes: &[u8],
    ) -> Result<PathBuf, String> {
        let path = self.portrait_path(campaign, remote, character, url)?;
        let parent = path.parent().ok_or("Invalid portrait cache path.")?;
        let mut encoded = Vec::new();
        decode_portrait(bytes)?
            .resize_to_fill(PORTRAIT_SIZE, PORTRAIT_SIZE, FilterType::Lanczos3)
            .write_to(&mut Cursor::new(&mut encoded), ImageFormat::Png)
            .map_err(|_| "Could not encode the portrait.")?;
        store(&path, &encoded)?;
        for other in Self::portraits(parent, character)? {
            if other != path {
                fs::remove_file(other).map_err(|_| "Could not remove an old portrait.")?;
            }
        }
        Ok(path)
    }
    pub fn load_all(&self, campaign: Uuid, remote: &str) -> Result<Vec<EntitySnapshot>, String> {
        self.load_with(campaign, remote, |_, error| Err(error))
    }
    pub fn load_with(
        &self,
        campaign: Uuid,
        remote: &str,
        mut on_error: impl FnMut(&str, String) -> Result<(), String>,
    ) -> Result<Vec<EntitySnapshot>, String> {
        let dir = self.directory(campaign, remote)?;
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let index = dir.join("roster-index");
        let ids: Option<std::collections::BTreeSet<String>> = if index.exists() {
            let bytes = fs::read(index).map_err(|_| "Could not read roster cache.")?;
            if bytes.len() > 65536 {
                return Err("Roster cache is too large.".into());
            }
            Some(serde_json::from_slice(&bytes).map_err(|_| "Invalid roster cache.")?)
        } else {
            None
        };
        let mut records = Vec::new();
        for item in
            fs::read_dir(dir).map_err(|_| "Could not read the character cache directory.")?
        {
            let path = item
                .map_err(|_| "Could not list character cache files.")?
                .path();
            if path.extension().is_none_or(|s| s != "json") {
                continue;
            }
            let id = path.file_stem().unwrap_or_default().to_string_lossy();
            if ids.as_ref().is_some_and(|ids| !ids.contains(id.as_ref())) {
                continue;
            }
            match read(&path, remote, &id) {
                Ok(record) => records.push(record),
                Err(error) => on_error(&id, error)?,
            }
        }
        records.sort_by(|a, b| a.definition.splat_name.cmp(&b.definition.splat_name));
        Ok(records)
    }
}
#[allow(
    clippy::disallowed_methods,
    reason = "the character cache is in the user cache folder, outside every campaign"
)]
fn store(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().unwrap();
    let fault = splat_content::file_fault::on_write(path);
    fs::create_dir_all(dir).map_err(&fault)?;
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(&fault)?;
    file.write_all(bytes)
        .and_then(|_| file.as_file().sync_all())
        .map_err(&fault)?;
    file.persist(path).map_err(|e| fault(e.error))?;
    Ok(())
}
fn valid_id(id: &str) -> Result<(), String> {
    if id.parse::<u64>().ok().is_none_or(|v| v == 0) || !id.bytes().all(|b| b.is_ascii_digit()) {
        Err("Invalid D&D Beyond ID.".into())
    } else {
        Ok(())
    }
}
fn decode_portrait(bytes: &[u8]) -> Result<DynamicImage, String> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_PORTRAIT_SIDE);
    limits.max_image_height = Some(MAX_PORTRAIT_SIDE);
    limits.max_alloc = Some(MAX_CACHE * 8);
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "Could not read the portrait.")?;
    reader.limits(limits);
    reader
        .decode()
        .map_err(|_| "The portrait is not a usable image.".into())
}
fn read(path: &Path, remote: &str, id: &str) -> Result<EntitySnapshot, String> {
    let record = Cache::read_file(path)?;
    if record.source.campaign_id != remote || record.source.character_id != id {
        return Err(format!(
            "Cached character identity does not match its path. Kept {}.",
            path.display()
        ));
    }
    Ok(record)
}
impl Cache {
    pub fn read_file(path: &Path) -> Result<EntitySnapshot, String> {
        let kept = |error: &str| format!("{error} Kept {}.", path.display());
        let mut bytes = Vec::new();
        fs::File::open(path)
            .and_then(|file| file.take(MAX_CACHE + 1).read_to_end(&mut bytes))
            .map_err(|_| kept("Could not read a cached character."))?;
        if bytes.len() as u64 > MAX_CACHE {
            return Err(kept("The cached character is too large."));
        }
        let cached: Cached<Source> = serde_json::from_slice(&bytes)
            .map_err(|_| kept("Invalid or unsupported character cache."))?;
        if cached.version != VERSION {
            return Err(kept("Unsupported character cache version."));
        }
        EntitySnapshot::from_source(cached.source).map_err(|error| kept(&error))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const CHARACTER: &str = "171105273";
    const REMOTE: &str = "8112390";

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        DynamicImage::new_rgb8(width, height)
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn a_portrait_is_cached_as_a_square_and_a_new_one_replaces_it() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::at(root.path().to_path_buf());
        let campaign = Uuid::new_v4();
        let first = "https://www.dndbeyond.com/avatars/1/1/first.jpeg?width=150";
        let saved = cache
            .save_portrait(campaign, REMOTE, CHARACTER, first, &png(300, 150))
            .unwrap();
        assert_eq!(image::image_dimensions(&saved).unwrap(), (512, 512));
        // The size options in an address do not make it a different portrait.
        assert_eq!(
            cache
                .portrait_path(
                    campaign,
                    REMOTE,
                    CHARACTER,
                    "https://www.dndbeyond.com/avatars/1/1/first.jpeg?width=999"
                )
                .unwrap(),
            saved
        );
        let second = "https://www.dndbeyond.com/avatars/1/1/second.jpeg";
        let replaced = cache
            .save_portrait(campaign, REMOTE, CHARACTER, second, &png(64, 64))
            .unwrap();
        assert_eq!(
            cache.find_portrait(campaign, REMOTE, CHARACTER).as_ref(),
            Some(&replaced)
        );
        assert_eq!(cache.find_portrait(campaign, REMOTE, "171105274"), None);
        assert!(!saved.exists());
    }

    #[test]
    fn another_characters_portrait_stays() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::at(root.path().to_path_buf());
        let campaign = Uuid::new_v4();
        let other = cache
            .save_portrait(campaign, REMOTE, "171105274", "https://a/b.png", &png(8, 8))
            .unwrap();
        cache
            .save_portrait(campaign, REMOTE, CHARACTER, "https://a/c.png", &png(8, 8))
            .unwrap();
        assert!(other.exists());
    }

    #[test]
    fn a_bad_portrait_leaves_the_old_one_and_the_roster_alone() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache::at(root.path().to_path_buf());
        let campaign = Uuid::new_v4();
        let saved = cache
            .save_portrait(campaign, REMOTE, CHARACTER, "https://a/b.png", &png(8, 8))
            .unwrap();
        assert!(
            cache
                .save_portrait(
                    campaign,
                    REMOTE,
                    CHARACTER,
                    "https://a/c.png",
                    b"not an image"
                )
                .is_err()
        );
        assert!(saved.exists());
        assert!(cache.load_all(campaign, REMOTE).unwrap().is_empty());
    }

    #[test]
    fn a_character_id_cannot_leave_the_cache() {
        let cache = Cache::at(std::env::temp_dir());
        assert!(
            cache
                .portrait_path(Uuid::new_v4(), REMOTE, "../../x", "https://a/b.png")
                .is_err()
        );
    }
}
