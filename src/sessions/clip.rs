//! The recordings of a session as files: what each one holds, what was made from it, how it ended,
//! and a delete that takes only the files that the DM saw.
use super::{RECORDINGS, body_of, file_stem, path_name};
use crate::design::{Status, colors, icons};
use crate::processing::{self as made, ProcessingPlan};
use splat_campaign::file_batch::{self, Identity, Print, Refusal, Seen, owned::Owned, trash::Bin};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

pub(super) const FAILED: &str = "Failed";
pub(super) const CANCELLED: &str = "Processing cancelled";
pub(super) const NO_MICROPHONE: &str = "the microphone is no longer connected";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Made {
    Summary,
    Marked,
    Review,
    First,
    Transcript,
}

impl Made {
    pub const ALL: [Self; 5] = [
        Self::Summary,
        Self::Marked,
        Self::Review,
        Self::First,
        Self::Transcript,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Self::Transcript => "Raw transcript",
            Self::Marked => "Transcript",
            Self::First => "First pass (unchecked)",
            Self::Review => "What the check changed",
            Self::Summary => "Summary",
        }
    }

    pub fn path(self, recording: &Path) -> PathBuf {
        match self {
            Self::Transcript => made::transcript_path(recording),
            Self::First => made::cleaned_path(recording),
            Self::Marked => made::marked_path(recording),
            Self::Review => made::review_path(recording),
            Self::Summary => made::summary_path(recording),
        }
    }
}

/// What a recording does now, or how it ended. Its row, its reader, the banner, the rail and the
/// session list draw from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clip {
    New,
    Partly,
    Processed,
    Warned,
    Cancelled,
    Failed,
    Stopped,
    AudioMissing,
    FilesKept,
    Saved,
    /// The recorder ended, and there is no file to show for it.
    Check,
    /// A requested restart failed before there was a new file.
    StartFailed,
    Recording,
    Silent,
    NotSaving,
    Stopping,
    Restarting,
    Processing,
}

impl Clip {
    pub fn needs_dm(self) -> bool {
        matches!(
            self,
            Self::Cancelled | Self::Failed | Self::Stopped | Self::Check | Self::StartFailed
        )
    }

    pub fn status(self) -> Status<'static> {
        let c = colors();
        let (good, bad, check) = (c.result.success, c.result.error, c.result.warning);
        let (icon, word, color) = match self {
            Self::New => (icons::DOCUMENT, "Not processed", c.muted),
            Self::Partly => (icons::DRAFT, "Partly processed", c.muted),
            Self::Processed => (icons::OK, "Processed", good),
            Self::Warned => (icons::WARN, "Check the result", check),
            Self::Cancelled => (icons::WARN, "Processing cancelled", check),
            Self::Failed => (icons::ERROR, "Processing failed", bad),
            Self::Stopped => (icons::WARN, "Recording stopped", check),
            Self::AudioMissing => (icons::ERROR, "Audio missing", bad),
            Self::FilesKept => (icons::WARN, "Files kept", check),
            Self::Saved => (icons::OK, "Recording saved", c.document.saved),
            Self::Check => (icons::ERROR, "Check recording", bad),
            Self::StartFailed => (icons::ERROR, "Recording did not start", bad),
            Self::Recording => (icons::RECORD, "Recording", c.text),
            Self::Silent => (icons::WARN, "Recording silence", check),
            Self::NotSaving => (icons::ERROR, "Not saving audio", bad),
            Self::Stopping => (icons::BUSY, "Stopping", c.connection.busy),
            Self::Restarting => (icons::BUSY, "Restarting", c.connection.busy),
            Self::Processing => (icons::AUDIO, "Processing", c.connection.busy),
        };
        Status { icon, word, color }
    }
}

pub fn recording_title(path: &Path) -> String {
    let stem = file_stem(path);
    match stem.split_once(' ') {
        Some((date, time)) => format!("{date} {}", time.replace('-', ":")),
        None => stem,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recording {
    pub path: PathBuf,
    pub name: String,
    pub title: String,
    pub seconds: Option<u64>,
    /// `None`: the audio is gone, and the texts made from it stay.
    pub bytes: Option<u64>,
    pub plan: Result<ProcessingPlan, String>,
    pub made: Vec<Made>,
    pub warning: Option<String>,
    pub status: Option<String>,
    pub clip: Clip,
    pub markers: Vec<Arc<Suggestion>>,
}

impl Recording {
    pub fn read(path: &Path, session: Uuid) -> Self {
        let bytes = fs::metadata(path).ok().map(|metadata| metadata.len());
        let warning = fs::read_to_string(made::warning_path(path)).ok();
        let status = fs::read_to_string(Owned::RecordingState { recording: path }.path()).ok();
        let checked =
            !(warning.as_ref()).is_some_and(|words| words.contains(made::NO_CHECK_WARNING));
        let mut texts = Made::ALL.to_vec();
        texts.retain(|made| made.path(path).exists() && (checked || *made != Made::Review));
        let clip = match status.as_deref() {
            Some(said) if said.starts_with(FAILED) => Clip::Failed,
            Some(said) if said.starts_with(CANCELLED) => Clip::Cancelled,
            Some(_) if bytes.unwrap_or(0) == 0 => Clip::AudioMissing,
            Some(_) => Clip::Stopped,
            None if bytes.is_none() => Clip::FilesKept,
            None if warning.is_some() => Clip::Warned,
            None if texts.contains(&Made::Summary) => Clip::Processed,
            None if texts.contains(&Made::Transcript) => Clip::Partly,
            None => Clip::New,
        };
        let layout = crate::recording::Layout::read(path).ok();
        Self {
            name: file_stem(path),
            title: recording_title(path),
            seconds: layout.map(|layout| layout.seconds()),
            plan: ProcessingPlan::read(path),
            markers: Suggestion::list(path, session),
            path: path.to_owned(),
            made: texts,
            bytes,
            warning,
            status,
            clip,
        }
    }

    pub fn has(&self, made: Made) -> bool {
        self.made.contains(&made)
    }

    /// The summary, and the best transcript so far. The others are steps on the way to them.
    pub fn is_result(&self, made: Made) -> bool {
        let best = [Made::Marked, Made::First, Made::Transcript];
        let best = best.into_iter().find(|made| self.has(*made));
        made == Made::Summary || Some(made) == best
    }

    pub fn replacing(&self) -> bool {
        self.plan
            .as_ref()
            .map_or_else(|_| self.has(Made::Summary), |plan| plan.replacing())
    }

    pub fn can_continue(&self) -> bool {
        !self.replacing() || matches!(self.clip, Clip::Failed | Clip::Cancelled)
    }

    pub fn size(&self) -> String {
        let Some(bytes) = self.bytes else {
            return "Audio removed".to_owned();
        };
        let length = self.seconds.map(made::elapsed);
        let length = length.unwrap_or_else(|| "Unknown length".to_owned());
        match bytes {
            0..1_000_000 => format!("{length} · {} KB", bytes.div_ceil(1_000)),
            _ => format!("{length} · {:.0} MB", bytes as f64 / 1_000_000.0),
        }
    }

    pub fn missing_input(&self) -> bool {
        (self.status.as_ref()).is_some_and(|words| words.contains(NO_MICROPHONE))
    }

    /// What the status file says after its first words, which `clip` tells.
    pub fn reason(&self) -> Option<&str> {
        let words = self.status.as_deref()?;
        Some(words.split_once(": ").map_or(words, |(_, why)| why))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub made: Made,
    pub nth: usize,
    pub index: usize,
    pub source: crate::timeline::RecordedMarker,
}

impl Suggestion {
    fn list(path: &Path, session: Uuid) -> Vec<Arc<Self>> {
        let name = file_stem(path);
        let mut list = Vec::new();
        for made in [Made::Marked, Made::Summary] {
            let text = fs::read_to_string(made.path(path)).unwrap_or_default();
            let markers = crate::timeline::parse_markers(body_of(&text)).into_iter();
            for (nth, marker) in markers.enumerate() {
                list.push(Arc::new(Self {
                    made,
                    nth,
                    index: list.len(),
                    source: crate::timeline::RecordedMarker::new(session, &name, marker),
                }));
            }
        }
        list
    }

    pub fn text(&self, path: &Path) -> Option<String> {
        let text = fs::read_to_string(self.made.path(path)).ok()?;
        let markers = crate::timeline::parse_markers(body_of(&text));
        (markers.get(self.nth) == Some(&self.source.marker)).then_some(text)
    }

    pub fn title(&self) -> &str {
        match self.source.marker.title.as_str() {
            "" => self.source.marker.kind.word(),
            title => title,
        }
    }
}

pub fn recordings_folder(folder: &Path, session: Uuid) -> PathBuf {
    folder.join(RECORDINGS).join(session.to_string())
}

#[cfg(any(test, feature = "test-support"))]
pub fn list_recordings(folder: &Path, session: Uuid) -> Vec<Recording> {
    read_recordings(folder, session, None).0
}

pub(super) fn read_recordings(
    folder: &Path,
    session: Uuid,
    campaign: Option<&super::Campaign>,
) -> (Vec<Recording>, Option<String>) {
    read_recordings_in(
        folder,
        session,
        &mut super::CampaignFolders::new(campaign.map(|c| c.files_in(folder))),
    )
}

pub(super) fn read_recordings_in(
    folder: &Path,
    session: Uuid,
    folders: &mut super::CampaignFolders,
) -> (Vec<Recording>, Option<String>) {
    let directory = recordings_folder(folder, session);
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Default::default(),
        Err(error) => return recording_entries(&directory, session, std::iter::once(Err(error))),
    };
    if let Err(why) = folders.check_folder(&directory) {
        return (Vec::new(), Some(why));
    }
    let entries = entries.map(|entry| entry.map(|file| file.path()));
    recording_entries(&directory, session, entries)
}

fn recording_entries(
    directory: &Path,
    session: Uuid,
    entries: impl Iterator<Item = std::io::Result<PathBuf>>,
) -> (Vec<Recording>, Option<String>) {
    let mut problem = None;
    let mut paths = std::collections::BTreeSet::new();
    for entry in entries {
        match entry {
            Ok(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let mut suffixes = crate::recording::EXTENSIONS.iter();
                if let Some(stem) = suffixes.find_map(|suffix| name.strip_suffix(suffix)) {
                    paths.insert(path.with_file_name(format!("{stem}.wav")));
                }
            }
            Err(error) => {
                problem = Some(format!(
                    "Splat could not list all recordings in {}. {}",
                    directory.display(),
                    splat_content::file_fault::cause(&error)
                ));
            }
        }
    }
    let recordings = paths.iter().map(|path| Recording::read(path, session));
    let mut recordings: Vec<_> = recordings.collect();
    recordings.sort_by(|a, b| b.name.cmp(&a.name));
    (recordings, problem)
}

pub(super) fn new_recording_path(folder: &Path, session: Uuid) -> PathBuf {
    let directory = recordings_folder(folder, session);
    directory.join(format!("{}.wav", crate::hermetic::local_stamp()))
}

#[derive(Clone, Debug)]
enum Kept {
    Print(Print),
    Identity(Identity),
}

/// The files of a recording as the DM saw them when asked to delete it. The audio goes last.
#[derive(Clone, Debug)]
pub struct RecordingShown {
    pub path: PathBuf,
    pub bin: Bin,
    files: Vec<(&'static str, PathBuf, Option<Kept>)>,
}

impl RecordingShown {
    pub fn of(path: &Path) -> Self {
        let texts = Made::ALL.map(|made| (made.word(), made.path(path)));
        let notes = [
            ("Warning", made::warning_path(path)),
            ("Status", Owned::RecordingState { recording: path }.path()),
        ];
        let texts = texts.into_iter().chain(notes).map(|(label, path)| {
            let bytes = fs::read(&path).ok();
            (
                label,
                path,
                bytes.map(|bytes| Kept::Print(Print::of(&bytes))),
            )
        });
        let audio = Identity::of(path).ok().map(Kept::Identity);
        Self {
            path: path.to_owned(),
            bin: Bin::of(path.parent().unwrap_or(path)),
            files: texts.chain([("Audio", path.to_owned(), audio)]).collect(),
        }
    }

    pub fn contents(&self) -> String {
        let files = self.files.iter().filter(|(.., kept)| kept.is_some());
        let labels: Vec<_> = files.map(|(label, ..)| *label).collect();
        labels.join(", ")
    }
}

/// Every file that can go goes. The words name what went, then each file that stays and why.
pub fn delete_recording(shown: &RecordingShown) -> Result<String, String> {
    let (mut gone, mut words) = (Vec::new(), Vec::new());
    for (_, path, kept) in &shown.files {
        let seen = match kept {
            Some(Kept::Print(print)) => Seen::Print(print),
            Some(Kept::Identity(identity)) => Seen::Identity(identity),
            None if path.exists() => Seen::Absent,
            None => continue,
        };
        match file_batch::discard(path, seen, &shown.bin) {
            Ok(_) => gone.push(path_name(path)),
            Err(Refusal::Changed) if !path.exists() => {}
            Err(Refusal::Changed | Refusal::Exists) => {
                words.push(format!(
                    "{} stays. It changed after you chose Delete.",
                    path_name(path)
                ));
            }
            Err(refusal) => words.push(refusal.words(path)),
        }
    }
    if gone.is_empty() && !words.is_empty() {
        return Err(format!("Nothing was deleted. {}", words.join(" ")));
    }
    let names = splat_campaign::and_list(&gone);
    words.insert(
        0,
        match shown.bin.is_trash() {
            _ if gone.is_empty() => "The files of this recording are gone.".to_owned(),
            true => format!("Moved {names} to the Trash."),
            false => format!("Deleted {names}."),
        },
    );
    Ok(words.join(" "))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    #[test]
    fn recordings_go_as_the_dm_saw_them() {
        use file_batch::trash::{TestTrash, set_test_trash};
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::from_u128(3);
        let folder = recordings_folder(dir.path(), id);
        fs::create_dir_all(&folder).unwrap();
        let wav = crate::recording::wav_bytes(&[0; 32_000]);
        let write = |name: &str, bytes: &[u8]| fs::write(folder.join(name), bytes).unwrap();
        write("2026-11-01 19-00.wav", &wav);
        write("2026-11-01 21-00.wav", &wav);
        write("2026-11-01 21-00.transcript.md", b"x");
        write(
            "2026-11-01 21-00.state.txt",
            b"Failed at part 3 of 24: busy",
        );
        let list = list_recordings(dir.path(), id);
        assert_eq!((list.len(), list[0].seconds), (2, Some(2)));
        assert_eq!(list[0].name, "2026-11-01 21-00", "the newest first");
        assert_eq!(list[0].made, [Made::Transcript]);
        assert_eq!((list[0].clip, list[1].clip), (Clip::Failed, Clip::New));
        assert_eq!(list[0].reason(), Some("busy"));
        let denied = std::io::ErrorKind::PermissionDenied.into();
        let [newest, older] = [0, 1].map(|at| Ok(list[at].path.clone()));
        let entries = [newest, Err(denied), older].into_iter();
        let (partial, problem) = recording_entries(&folder, id, entries);
        assert!(partial == list && problem.unwrap().contains(&*folder.to_string_lossy()));
        // A sync replaced the audio after the question. It stays, and is named.
        let shown = RecordingShown::of(&list[0].path);
        write("other.wav", &wav);
        fs::rename(folder.join("other.wav"), &list[0].path).unwrap();
        let told = delete_recording(&shown).unwrap();
        let kept = "Deleted 2026-11-01 21-00.transcript.md and 2026-11-01 21-00.state.txt. 2026-11-01 21-00.wav stays. It changed after you chose Delete.";
        assert_eq!(told, kept);
        for one in &list {
            delete_recording(&RecordingShown::of(&one.path)).unwrap();
        }
        assert!(list_recordings(dir.path(), id).is_empty());

        // Texts without audio. One changed and one came after the question: both stay.
        write("evening.transcript.md", b"Words");
        write("evening.summary.md", b"Summary");
        let row = list_recordings(dir.path(), id).remove(0);
        let shown = RecordingShown::of(&row.path);
        assert_eq!(shown.contents(), "Summary, Raw transcript");
        write("evening.summary.md", b"Synced summary");
        write("evening.review.md", b"A review");
        let told = delete_recording(&shown).unwrap();
        let kept = "Deleted evening.transcript.md. evening.summary.md stays. It changed after you chose Delete. evening.review.md stays. It changed after you chose Delete.";
        assert_eq!(told, kept);
        let summary = folder.join("evening.summary.md");
        assert_eq!(fs::read(&summary).unwrap(), b"Synced summary");
        // One file that cannot go stops only itself, and the words name it and why.
        let data = dir.path().join("data");
        let trash = data.join("Trash/files/evening.transcript.md");
        let data = Some(data);
        set_test_trash(TestTrash { data, top: None });
        write("evening.transcript.md", b"Words");
        let shown = RecordingShown::of(&row.path);
        let shut = std::os::unix::fs::PermissionsExt::from_mode(0o000);
        fs::set_permissions(&summary, shut).unwrap();
        let review = folder.join("evening.review.md");
        fs::remove_file(review).unwrap();
        let told = delete_recording(&shown).unwrap();
        set_test_trash(TestTrash::default());
        assert!(!told.contains("review"), "{told}");
        assert!(told.starts_with("Moved evening.transcript.md to the Trash. Splat has no permission to read evening.summary.md"));
        assert!(trash.exists() && summary.exists());
    }
}
