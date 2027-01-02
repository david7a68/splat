//! The app's routes to per-user state and to values that differ between runs. Test builds use the
//! `closed` variant, so a test cannot reach the user's files, a native dialog or the real clock.

fn day_and_time(ms: i64, zone: jiff::tz::TimeZone) -> [String; 2] {
    let at = jiff::Timestamp::from_millisecond(ms).unwrap_or_default();
    let at = at.to_zoned_datetime(zone);
    ["%Y-%m-%d", "%H:%M"].map(|format| at.strftime(format).to_string())
}

#[cfg(not(any(test, feature = "test-support")))]
pub use open::*;

#[cfg(not(any(test, feature = "test-support")))]
mod open {
    use splat::character::Cache;
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;
    use uuid::Uuid;

    pub fn character_cache() -> Result<Cache, String> {
        Cache::user()
    }

    pub fn documents() -> Option<PathBuf> {
        let dirs = directories::UserDirs::new()?;
        let folder = dirs.document_dir().unwrap_or(dirs.home_dir());
        Some(folder.to_path_buf())
    }

    pub fn pick_folder(parent: Option<&Path>) -> Option<PathBuf> {
        let dialog = rfd::FileDialog::new();
        match parent {
            Some(parent) => dialog.set_directory(parent),
            None => dialog,
        }
        .pick_folder()
    }

    /// One image. The dialog starts in the campaign, whose images need no copy.
    pub fn pick_image(folder: Option<&Path>) -> Option<PathBuf> {
        let dialog = rfd::FileDialog::new().add_filter("Images", splat::content::art::FORMATS);
        match folder {
            Some(folder) => dialog.set_directory(folder),
            None => dialog,
        }
        .pick_file()
    }

    pub fn pick_images() -> Option<Vec<PathBuf>> {
        rfd::FileDialog::new()
            .add_filter("Images", splat::content::art::FORMATS)
            .pick_files()
    }

    pub fn new_uuid() -> Uuid {
        Uuid::new_v4()
    }

    pub fn now() -> u64 {
        splat::character::now()
    }

    pub fn now_ms() -> i64 {
        jiff::Timestamp::now().as_millisecond()
    }

    /// The day and the time of day here.
    pub fn local_time(ms: i64) -> [String; 2] {
        super::day_and_time(ms, jiff::tz::TimeZone::system())
    }

    pub fn file_time(path: &Path) -> Option<u64> {
        modified_time(&std::fs::metadata(path).ok()?)
    }

    pub fn modified_time(metadata: &std::fs::Metadata) -> Option<u64> {
        let since = metadata.modified().ok()?;
        let since = since.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some(since.as_secs())
    }

    /// Local time, because a session's date is the DM's date.
    fn local(format: &str) -> String {
        jiff::ZonedDateTime::now().strftime(format).to_string()
    }

    pub fn today() -> String {
        local("%Y-%m-%d")
    }

    pub fn local_clock() -> String {
        local("%H:%M:%S")
    }

    pub fn local_stamp() -> String {
        local("%Y-%m-%d %H-%M")
    }

    pub fn image_stamp() -> String {
        local("%Y%m%d%H%M%S")
    }

    /// This computer's lasting identity and its name. The identity is outside the vault, so each
    /// computer keeps its own.
    #[allow(
        clippy::disallowed_methods,
        reason = "the device id is in the user config folder, outside every campaign"
    )]
    pub fn device() -> (Uuid, String) {
        static DEVICE: OnceLock<(Uuid, String)> = OnceLock::new();
        let read = || {
            let file = directories::ProjectDirs::from("", "", "splat")
                .map(|dirs| dirs.config_dir().join("device-id"));
            let saved = file
                .as_ref()
                .and_then(|file| std::fs::read_to_string(file).ok());
            let id = saved
                .and_then(|text| text.trim().parse().ok())
                .unwrap_or_else(|| {
                    let id = Uuid::new_v4();
                    if let Some(file) = &file {
                        let _ = file.parent().map(std::fs::create_dir_all);
                        let _ = std::fs::write(file, id.to_string());
                    }
                    id
                });
            let mut name = [0u8; 256];
            // SAFETY: the buffer is valid for its length, and the call writes inside it.
            unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) };
            let name = String::from_utf8_lossy(&name);
            let name = name.trim_matches(['\0', ' ']);
            let known = if name.is_empty() {
                "another computer"
            } else {
                name
            };
            (id, known.to_owned())
        };
        DEVICE.get_or_init(read).clone()
    }
}

#[cfg(any(test, feature = "test-support"))]
pub use closed::*;

#[cfg(any(test, feature = "test-support"))]
pub mod closed {
    use splat::character::Cache;
    use std::path::{Path, PathBuf};
    use std::{cell::Cell, sync::OnceLock};
    use uuid::Uuid;

    /// A fixed clock, so "Fetched 3 h ago" renders the same on every run.
    pub const FIXED_NOW: u64 = 1_767_236_400;

    static CACHE_ROOT: OnceLock<PathBuf> = OnceLock::new();

    thread_local! {
        static NOW: Cell<u64> = const { Cell::new(FIXED_NOW) };
        static NEXT_UUID: Cell<Option<u128>> = const { Cell::new(None) };
        static NEXT_FOLDER: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
        static NEXT_IMAGES: Cell<Option<Vec<PathBuf>>> = const { Cell::new(None) };
        static DOCUMENTS: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    }

    /// Open the character cache at a temporary folder for this test process.
    /// Without this call, every character cache request fails.
    pub fn use_cache_root(root: PathBuf) {
        assert!(root.starts_with(std::env::temp_dir()));
        assert_eq!(CACHE_ROOT.get_or_init(|| root.clone()), &root);
    }

    /// Make `new_uuid` repeatable on this thread. Other tests keep random IDs.
    pub fn repeatable_uuids(start: u128) {
        NEXT_UUID.with(|next| next.set(Some(start)));
    }

    pub fn character_cache() -> Result<Cache, String> {
        CACHE_ROOT
            .get()
            .cloned()
            .map(Cache::at)
            .ok_or_else(|| "Test builds have no character cache.".to_owned())
    }

    pub fn documents() -> Option<PathBuf> {
        let shared = || format!("splat-test-documents-{}", std::process::id());
        let own = DOCUMENTS.with_borrow(Option::clone);
        Some(own.unwrap_or_else(|| std::env::temp_dir().join(shared())))
    }

    /// Each shell has its own documents folder, because tests and whole runs go side by side.
    pub fn documents_in(folder: PathBuf) {
        DOCUMENTS.set(Some(folder));
    }

    pub fn pick_folder(_: Option<&Path>) -> Option<PathBuf> {
        NEXT_FOLDER.with(|folder| folder.borrow_mut().take())
    }

    pub fn pick_image(_: Option<&Path>) -> Option<PathBuf> {
        NEXT_IMAGES.take()?.into_iter().next()
    }

    pub fn pick_images() -> Option<Vec<PathBuf>> {
        NEXT_IMAGES.take()
    }

    pub fn next_images(paths: Vec<PathBuf>) {
        NEXT_IMAGES.set(Some(paths));
    }

    /// Forget a folder that an earlier test on this thread did not pick.
    pub fn clear_next_folder() {
        NEXT_FOLDER.with(|folder| *folder.borrow_mut() = None);
    }

    pub fn next_folder(path: PathBuf) {
        NEXT_FOLDER.with(|folder| *folder.borrow_mut() = Some(path));
    }

    pub fn new_uuid() -> Uuid {
        NEXT_UUID.with(|next| match next.get() {
            Some(value) => {
                next.set(Some(value + 1));
                Uuid::from_u128(value)
            }
            None => Uuid::new_v4(),
        })
    }

    pub fn now() -> u64 {
        NOW.get()
    }

    pub fn now_ms() -> i64 {
        NOW.get() as i64 * 1000
    }

    pub fn local_time(ms: i64) -> [String; 2] {
        super::day_and_time(ms, jiff::tz::TimeZone::UTC)
    }

    /// Move the clock only while this test reads the app. File times stay fixed.
    pub fn with_now<T>(now: u64, read: impl FnOnce() -> T) -> T {
        struct Restore(u64);
        impl Drop for Restore {
            fn drop(&mut self) {
                NOW.set(self.0);
            }
        }
        let _restore = Restore(NOW.replace(now));
        read()
    }

    pub fn today() -> String {
        crate::roster::calendar_date(FIXED_NOW)
    }

    pub fn local_clock() -> String {
        "19:00:00".to_owned()
    }

    pub fn local_stamp() -> String {
        format!("{} 19-00", today())
    }

    pub fn image_stamp() -> String {
        format!("{}190000", today().replace('-', ""))
    }

    /// One fixed computer, so a test never reads the user's config folder.
    pub fn device() -> (Uuid, String) {
        (Uuid::from_u128(0x5e17), "This computer".to_owned())
    }

    /// The fixed clock, for a file too: a real one would change every capture of its date.
    pub fn modified_time(_: &std::fs::Metadata) -> Option<u64> {
        Some(FIXED_NOW)
    }

    pub fn file_time(_: &Path) -> Option<u64> {
        Some(FIXED_NOW)
    }
}
