//! The campaign's DM screen as Splat read it from `DM screen.json`, following the file: read when
//! the campaign opens, when the window comes back from another program, and every second while
//! the page is shown, so a change from outside (a sync, an editor) is read when it lands. Only
//! the file of that exact name is read; a sync conflict's copy under another name is not.
//!
//! Every write goes through one commit (`screen::hold`), which replaces the file only while it
//! holds the bytes Splat read (`DmScreen::bytes`).
use super::{Grid, file};
use crate::state_context::StateContext;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The file's name, in the campaign's root. Only the model joins it to a folder
/// ([`ScreenFile`]); the GUI shows it as [`FileName`].
pub(super) const FILE: &str = "DM screen.json";

/// The DM screen file's name, in the DM's words: it shows, and it makes no path.
///
/// ```compile_fail
/// let _ = std::path::Path::new("Heralds").join(splat::screen_file::FileName); // <- a path
/// ```
///
/// ```
/// let _ = format!("Splat cannot read {}.", splat::screen_file::FileName);
/// ```
pub struct FileName;

impl std::fmt::Display for FileName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(FILE)
    }
}

/// The DM screen file of one campaign: what the page and the keys compare, and the scope of
/// its Undo results. It gives no path outside the model, so only the model writes the file (its
/// one commit, `DmScreen::commit`, and its Undo) and, in tests, the harness
/// (`ScreenFile::outside_write`).
///
/// ```compile_fail
/// fn f(screen: &splat::screen_file::DmScreen) {
///     std::fs::write(screen.file().unwrap(), b"{}").unwrap(); // <- a write around the model
/// }
/// ```
///
/// ```
/// fn f(screen: &splat::screen_file::DmScreen) {
///     let _same = screen.file() == screen.file();
/// }
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ScreenFile(PathBuf);

impl ScreenFile {
    /// The DM screen file of the campaign in folder `root`.
    fn in_folder(root: &Path) -> Self {
        Self(root.join(FILE))
    }

    /// The path, for the model's own reads and writes.
    pub(super) fn path(&self) -> &Path {
        &self.0
    }

    /// Tests only: the file's bytes.
    #[cfg(test)]
    pub(crate) fn read(&self) -> std::io::Result<Vec<u8>> {
        std::fs::read(&self.0)
    }

    /// Tests only: the file's words.
    #[cfg(test)]
    pub(crate) fn read_to_string(&self) -> std::io::Result<String> {
        std::fs::read_to_string(&self.0)
    }

    /// Tests only: `bytes` go into the file as a sync or an editor would put them. Only the
    /// harness has the leave (`gui::harness::OutsideWriter`), so only its two ways write the
    /// file (`Shell::outside_change`, `Shell::unread_screen_change`).
    #[cfg(test)]
    pub(crate) fn outside_write(
        &self,
        _leave: &crate::gui::harness::OutsideWriter,
        bytes: &[u8],
    ) -> std::io::Result<()> {
        splat_campaign::file_batch::outside::write(&self.0, bytes)
    }
}

/// How often a shown DM screen looks at its file for a change from outside.
const CHECK_EVERY: Duration = Duration::from_secs(1);

/// Tests only: the source file whose request for a frame is the DM screen's own wake
/// (`Waker::come_due_of`).
#[cfg(test)]
pub(crate) const ASKS_FOR_ITS_WAKE: &str = file!();

/// The follow of one file: its timer, the read's due time and the request for the frame that
/// reads, in one object, so no caller can ask for a read and forget the frame that makes it.
/// (Trackers and the Timeline keep their own one-second reads; moving them onto this is a
/// follow-up.)
#[derive(Default)]
pub struct Follow {
    checked: Option<Instant>,
    /// When it asked to be woken last (its own record of its wake, beside the shared one).
    wake: Option<Instant>,
    /// Tests only: how far this follower's own clock is ahead of the machine's.
    #[cfg(test)]
    ahead: Duration,
}

impl Follow {
    /// This follower's clock.
    fn now(&self) -> Instant {
        #[cfg(test)]
        return Instant::now() + self.ahead;
        #[cfg(not(test))]
        Instant::now()
    }

    /// Whether to read the file now: `look` (the window came back from another program), or a
    /// second passed while it is `shown`. While shown, it asks for the frame that reads next,
    /// so a change lands while nothing else moves.
    pub fn due(&mut self, shown: bool, look: bool, ctx: &StateContext) -> bool {
        self.due_at(self.now(), shown, look, ctx)
    }

    /// `due`, at `now`.
    pub(super) fn due_at(
        &mut self,
        now: Instant,
        shown: bool,
        look: bool,
        ctx: &StateContext,
    ) -> bool {
        let due = look
            || (shown
                && self
                    .checked
                    .is_none_or(|at| now.saturating_duration_since(at) >= CHECK_EVERY));
        if due {
            self.checked = Some(now);
        }
        if shown {
            self.wake = Some(now + CHECK_EVERY);
            ctx.request_repaint_after(CHECK_EVERY);
        }
        due
    }

    /// The file was read now, by another way (a campaign opened, a write's check).
    fn read_now(&mut self) {
        self.checked = Some(self.now());
    }

    /// Tests only: move this follower's clock to the wake it asked for, and say whether it had
    /// asked for one (`Shell::outside_change`): no other part's timer and no sleep.
    #[cfg(test)]
    pub(super) fn go_to_its_wake(&mut self) -> bool {
        let Some(wake) = self.wake else {
            return false;
        };
        let now = self.now();
        if wake > now {
            self.ahead += wake - now;
        }
        true
    }
}

/// The grids of one DM screen: one or more.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    grids: Vec<Grid>,
    /// The file's top-level fields that this Splat does not know, kept through every write.
    pub(super) extra: serde_json::Map<String, serde_json::Value>,
}

impl Screen {
    pub(super) fn new(grids: Vec<Grid>) -> Self {
        assert!(!grids.is_empty(), "a DM screen has at least one grid");
        Self {
            grids,
            extra: serde_json::Map::new(),
        }
    }

    /// Its grids, in their order (the band's dots, Ctrl+1 to Ctrl+9).
    pub fn grids(&self) -> &[Grid] {
        &self.grids
    }

    /// Its grids, to change before a write (`screen::write`); never left empty.
    pub(super) fn grids_mut(&mut self) -> &mut Vec<Grid> {
        &mut self.grids
    }
}

/// Why `DM screen.json` cannot be read: the reason, and the line it is on when the parser knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    pub reason: String,
    pub line: Option<usize>,
}

impl Unreadable {
    pub fn headline(&self) -> String {
        match self.line {
            Some(line) => format!("Splat cannot read line {line} of {FILE}."),
            None => format!("Splat cannot read {FILE}."),
        }
    }

    /// The parser's words, as a sentence with no place in it (the line is kept apart).
    pub(super) fn of(error: &serde_json::Error) -> Self {
        let words = error.to_string();
        let words = words
            .rsplit_once(" at line ")
            .map_or(words.as_str(), |(words, _)| words);
        Self {
            reason: sentence(words),
            line: (error.line() > 0).then_some(error.line()),
        }
    }

    /// A file of another version.
    pub(super) fn version(version: u32) -> Self {
        Self {
            reason: format!(
                "It is version {version}, and this Splat reads version {}.",
                file::VERSION
            ),
            line: None,
        }
    }

    /// The system refused the read.
    fn io(error: &std::io::Error) -> Self {
        let reason = match error.kind() {
            std::io::ErrorKind::PermissionDenied => "Splat may not read it.",
            std::io::ErrorKind::IsADirectory => "It is a folder, not a file.",
            _ => "The system could not read it.",
        };
        Self {
            reason: reason.to_owned(),
            line: None,
        }
    }

    /// The fault's words in its one form (`outcome::fault_words`):
    /// `DM screen.json · line 3: Expected value.`
    pub fn words(&self) -> String {
        crate::design::outcome::fault_words(self).to_string()
    }
}

impl crate::design::outcome::Fault for Unreadable {
    fn severity(&self) -> crate::design::outcome::Severity {
        crate::design::outcome::Severity::CannotRead
    }

    fn place(&self) -> Option<crate::design::outcome::FaultPlace<'_>> {
        Some(crate::design::outcome::FaultPlace {
            name: FILE.into(),
            line: self.line.and_then(|line| u32::try_from(line).ok()),
        })
    }

    fn cause(&self) -> crate::design::outcome::Sentence {
        crate::timeline::page::as_sentence(&self.reason)
    }
}

/// Words from outside the app, with a capital, curly quotes for the parser's backticks, and an
/// end mark.
fn sentence(words: &str) -> String {
    let mut open = true;
    let words: String = words
        .trim()
        .chars()
        .map(|letter| match letter {
            '`' => {
                open = !open;
                if open { '”' } else { '“' }
            }
            letter => letter,
        })
        .collect();
    let words = words.as_str();
    let mut letters = words.chars();
    let mut sentence: String = letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default();
    if !sentence.ends_with(['.', '?', '!']) {
        sentence.push('.');
    }
    sentence
}

/// The active campaign's DM screen, as read from its file.
pub struct DmScreen {
    /// The campaign root it follows.
    root: Option<PathBuf>,
    /// What the file gave: the DM screen, or why it cannot be read. The built-in DM screen
    /// while there is no file.
    pub(super) read: Result<Screen, Unreadable>,
    /// Available for viewing only. Holds and commits always use the actual file.
    temporary: Option<Screen>,
    /// The bytes Splat read: `None` while it has not read the file, `Some(None)` when there was
    /// no file.
    pub(super) bytes: Option<Option<Vec<u8>>>,
    /// The layout started without a file in this campaign. The first local
    /// write must not resize every tile during a drag or a rename.
    fit_starter: bool,
    follow: Follow,
    /// Advances each time what was read changes, so the window's state kept for its tiles is
    /// matched to it again (`DmScreen::holds`).
    revision: crate::design::memo::Revised<u64>,
    /// Each tile's last action. A campaign switch drops the whole history.
    pub(super) history: super::write::History,
    /// The last completed write of this screen. A refusal keeps its warning.
    pub(super) write_warning: Option<String>,
    /// The answer to the last act that did not land, until a write lands.
    pub(super) answer: Option<super::write::Answer>,
    /// A tile act's refusal, its tile's own (`DmScreen::refused`).
    pub(super) refusal: Option<super::write::TileRefusal>,
    /// What the file said for each tile, with its revision: the one record a hold compares.
    pub(super) said: file::FileSaid,
}

impl Default for DmScreen {
    fn default() -> Self {
        Self {
            root: None,
            read: Ok(file::built_in()),
            temporary: None,
            bytes: None,
            fit_starter: false,
            follow: Follow::default(),
            revision: crate::design::memo::Revised::new(0),
            history: Default::default(),
            answer: None,
            write_warning: None,
            refusal: None,
            said: file::FileSaid::default(),
        }
    }
}

impl DmScreen {
    /// Once a frame: follow the campaign at `root`. A new campaign is read at once; `look` reads
    /// now (the window came back from another program); while the page is `shown`, the file is
    /// read every second, and a frame is asked for then, so a change lands while nothing else
    /// moves. Only new bytes are parsed.
    pub fn follow(&mut self, root: Option<&Path>, shown: bool, look: bool, ctx: &StateContext) {
        if root != self.root.as_deref() {
            *self = Self {
                root: root.map(Path::to_path_buf),
                ..Self::default()
            };
            self.read_file();
            self.advance_file();
            return;
        }
        if root.is_none() {
            return;
        }
        if self.follow.due(shown, look, ctx) {
            self.read_file();
        }
    }

    /// Advance a legacy campaign on open. A sync that wins the comparison keeps its bytes.
    fn advance_file(&mut self) {
        use super::write::{Checked, write_checked};
        let (Some(path), Some(Some(before)), Ok(screen)) =
            (self.file(), &self.bytes, self.read.as_ref())
        else {
            return;
        };
        if !file::is_legacy(before) {
            return;
        }
        let after = file::write(screen);
        match write_checked(path.path(), Some(before.clone()), Some(after.clone())) {
            Checked::Written(_) => self.take(Some(after)),
            Checked::ChangedSince(_) => self.read_file(),
            Checked::Unread(_) | Checked::NotSaved(_) => {}
        }
    }

    /// Read the file now, and take what it holds when its bytes changed.
    pub(super) fn read_file(&mut self) {
        self.follow.read_now();
        let Some(file) = self.file() else { return };
        let bytes = match std::fs::read(file.path()) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                if self.read.as_ref().err() != Some(&Unreadable::io(&error)) {
                    self.read = Err(Unreadable::io(&error));
                    self.bytes = None;
                    self.changed();
                }
                return;
            }
        };
        if self.bytes.as_ref() == Some(&bytes) {
            return;
        }
        // A transient read failure keeps the tickets. Different bytes end them together.
        self.history.read(bytes.as_deref());
        self.fit_starter = bytes.is_none();
        self.take(bytes);
    }

    /// Take `bytes` as what the file holds: the DM screen they give, or why they cannot be read.
    pub(super) fn take(&mut self, bytes: Option<Vec<u8>>) {
        // What the file said for each tile follows the read; a file that cannot be read keeps
        // the last one, so a hold made before it stands when the same words read again.
        let read = match &bytes {
            None => {
                let screen = file::built_in();
                self.said.read(file::objects_of(&screen));
                Ok(screen)
            }
            Some(bytes) => file::read_said(bytes).map(|(screen, objects)| {
                self.said.read(objects);
                screen
            }),
        };
        if read.is_ok() {
            self.temporary = None;
        }
        self.read = read;
        self.bytes = Some(bytes);
        // What Splat took is what the file holds now: the next look is a second away.
        self.follow.read_now();
        self.changed();
    }

    /// What was read changed.
    fn changed(&mut self) {
        self.revision.revise(|reads| {
            *reads += 1;
            crate::design::memo::Changed::Yes
        });
    }

    /// The revision of what was read.
    pub fn revision(&self) -> crate::design::memo::Revision {
        self.revision.revision()
    }

    /// Keep the original sizing mode until another layout is loaded.
    pub fn fits_window(&self) -> bool {
        self.temporary() || self.fit_starter
    }

    /// Use the starter grid without replacing or ignoring changes to the broken file.
    pub fn use_temporary(&mut self) {
        if self.read.is_err() && self.temporary.is_none() {
            self.temporary = Some(file::built_in());
            self.changed();
        }
    }

    pub fn temporary(&self) -> bool {
        self.temporary.is_some()
    }

    pub(super) fn displayed(&self) -> Result<&Screen, &Unreadable> {
        self.temporary.as_ref().map_or_else(|| self.screen(), Ok)
    }

    /// The DM screen, or why its file cannot be read.
    pub fn screen(&self) -> Result<&Screen, &Unreadable> {
        self.read.as_ref()
    }

    /// The file, while a campaign is open.
    pub fn file(&self) -> Option<ScreenFile> {
        self.root.as_deref().map(ScreenFile::in_folder)
    }

    /// Tests only: bring the follower to the wake it asked for (see `Follow::go_to_its_wake`).
    #[cfg(test)]
    pub(crate) fn follower_to_its_wake(&mut self) -> bool {
        self.follow.go_to_its_wake()
    }

    /// The campaign root it follows.
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }
}
