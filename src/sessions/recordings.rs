//! The recorder, the processing job, and the recordings of the open session.
use super::*;
use crate::processing::{AudioPlan, Replace};
use crate::sessions::{RecordingShown, Suggestion};

const SAVED_WORD_FOR: Duration = Duration::from_secs(8);
const MISSING_INPUT_ERROR: &str = "no such device";
const STOPPED: &str = "Stopped by itself:";
const CANCELLED: &str = "Processing cancelled";
const RECORDED_CONTEXT: &str = "the recorded session’s name, notes and events";
const NO_FOLDER: &str = "Session folder is gone. Edit the session folder before recording.";
const DRAFT_WARNING: &str = "> This is a draft from an LLM. Check it against your own memory.\n";

/// What processing made from a recording, in the order of the tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Made {
    Summary,
    Marked,
    Review,
    Transcript,
    First,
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
            Self::Marked => "Final transcript",
            Self::First => "First pass (unchecked)",
            Self::Review => "What the check changed",
            Self::Summary => "Summary",
        }
    }

    pub fn path(self, recording: &Path) -> PathBuf {
        match self {
            Self::Transcript => processing::transcript_path(recording),
            Self::First => processing::cleaned_path(recording),
            Self::Marked => processing::marked_path(recording),
            Self::Review => processing::review_path(recording),
            Self::Summary => processing::summary_path(recording),
        }
    }
}

/// The recorder and the session that it records.
pub struct Live {
    pub session: Uuid,
    pub label: String,
    pub recorder: Recorder,
}

impl Live {
    pub fn length(&self) -> String {
        processing::elapsed(self.recorder.seconds())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AlertKind {
    Stopped,
    Unverified,
    Failed,
    Cancelled,
}

impl AlertKind {
    fn of_recorder(self) -> bool {
        matches!(self, Self::Stopped | Self::Unverified)
    }
}

/// A fault of the recorder or of the job, on every page until the DM ends it.
pub struct Alert {
    pub kind: AlertKind,
    pub words: String,
    pub session: Uuid,
    pub recording: Option<Recording>,
    /// The recorder's own words.
    pub said: Option<String>,
    /// Why the last try did not start.
    pub problem: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct RecordingStatus {
    pub icon: &'static str,
    pub word: &'static str,
    pub icon_color: Color,
    pub word_color: Color,
}

pub(super) fn status(icon: &'static str, word: &'static str, color: Color) -> RecordingStatus {
    RecordingStatus {
        icon,
        word,
        icon_color: color,
        word_color: color,
    }
}

/// A question before the recorder starts. The press must match what the DM read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordRequest {
    pub session: Uuid,
    pub switch_from: Option<Uuid>,
    pub fight: Option<Uuid>,
    input: Option<String>,
}

/// Why a recording cannot be processed, and the setting that repairs it.
pub struct ProcessBlock {
    pub words: String,
    pub link: Option<SettingsLink>,
}

/// The words of one recording, in parts by time.
pub struct Reading {
    pub recording: PathBuf,
    pub title: String,
    pub made: Made,
    pub error: Option<String>,
    pub summary: Option<String>,
    pub full_text: Arc<str>,
    pub short_of: Option<(u64, u64)>,
    pub parts: Vec<(String, String)>,
    pub part: usize,
    /// The part's words, up to the marker's line if the DM came from a marker.
    pub body: Arc<str>,
    pub marker: Option<ReadMarker>,
    /// A new part: the page starts it at the top.
    pub fresh: bool,
    marker_ranges: Vec<std::ops::Range<usize>>,
}

#[derive(Clone)]
pub struct ReadMarker {
    pub suggestion: Arc<Suggestion>,
    pub words: Arc<str>,
    pub after: Arc<str>,
}

impl Reading {
    /// Show a part, opened at `marker` when that starts at a byte of the part.
    fn show(&mut self, part: usize, marker: Option<(Arc<Suggestion>, usize)>) {
        let (time, text) = &self.parts[part];
        let mut body = text.replace(DRAFT_WARNING, "");
        if self.parts.len() > 1
            && let Some(rest) = body.trim_start().strip_prefix(&format!("## {time}"))
            && rest.starts_with('\n')
        {
            body = rest.trim_start().to_owned();
        }
        self.marker = marker.and_then(|(suggestion, offset)| {
            let start = place_in_body(text, &body, offset);
            let words = suggestion.source.marker.reading_words();
            let after = body.get(start..)?.strip_prefix(&words)?.into();
            let words = words.strip_prefix("**")?.strip_suffix("**")?.into();
            body.truncate(start);
            Some(ReadMarker {
                suggestion,
                words,
                after,
            })
        });
        (self.part, self.body, self.fresh) = (part, body.into(), true);
    }

    /// The part that holds a byte of the full text, and the place in it.
    fn part_at(&self, mut byte: usize) -> Option<(usize, usize)> {
        for (part, (_, words)) in self.parts.iter().enumerate() {
            if byte < words.len() {
                return Some((part, byte));
            }
            byte -= words.len();
        }
        None
    }
}

fn place_in_body(text: &str, body: &str, offset: usize) -> usize {
    let rest = &text[offset..];
    let hidden = rest.matches(DRAFT_WARNING).count() * DRAFT_WARNING.len();
    body.len().saturating_sub(rest.len() - hidden)
}

fn part_seconds(time: &str) -> Option<u32> {
    let mut fields = time.split(':').map(|field| field.parse::<u32>().ok());
    Some(fields.next()?? * 3600 + fields.next()?? * 60 + fields.next()??)
}

pub fn clock(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours == 0 {
        format!("{minutes}:{seconds:02}")
    } else {
        format!("{hours}:{minutes:02}:{seconds:02}")
    }
}

fn plain_recorder_words(said: &str) -> Option<&'static str> {
    let said = said.to_lowercase();
    [
        (MISSING_INPUT_ERROR, "the microphone is no longer connected"),
        (
            "device or resource busy",
            "another program is using the microphone",
        ),
        (
            "permission denied",
            "the system did not let Splat use the microphone",
        ),
    ]
    .into_iter()
    .find_map(|(known, plain)| said.contains(known).then_some(plain))
}

fn recorder_said(said: &str) -> String {
    let said = said.trim().trim_end_matches(['.', '!', '?']);
    format!("The recorder said: {said}.")
}

fn recording_context(label: &str, body: &str, events: &[String]) -> String {
    format!(
        "{label}\n\n{}\n\nEvents the DM already recorded:\n{}",
        crate::sessions::shareable_words(body),
        events.join("\n")
    )
}

pub fn processing_llm(settings: &ProcessingSettings) -> String {
    let config = settings.in_use();
    if config.provider == processing::Provider::CodexCli {
        format!("Codex ({})", config.llm_model.trim())
    } else {
        processing::host(&config.llm_url)
    }
}

/// What processing sends, and to whom.
pub fn recording_destination(
    settings: &ProcessingSettings,
    plan: AudioPlan,
    draft: bool,
) -> String {
    let review = format!(
        "{} receives the raw transcript, any saved first pass (unchecked) and {RECORDED_CONTEXT} (notes from the {}).",
        processing_llm(settings),
        if draft { "current draft" } else { "saved file" }
    );
    let audio = match plan {
        AudioPlan::TranscriptOnly => return format!("{review} The audio is not sent again."),
        AudioPlan::Remaining { first, total } => {
            format!("The rest of the audio (parts {first} to {total})")
        }
        AudioPlan::All => "The audio".to_owned(),
    };
    let config = settings.in_use();
    let prompt = if processing::accepts_prompt(&config.speech_model) {
        format!(
            " Each part includes the session and campaign names and up to {} characters of earlier transcript text.",
            processing::SPEECH_PROMPT_CHARACTERS
        )
    } else {
        String::new()
    };
    let speech = processing::host(&config.speech_url);
    format!("{audio} goes to {speech} for a transcript.{prompt}\n{review}")
}

impl Recording {
    pub fn views(&self) -> impl Iterator<Item = Made> + '_ {
        Made::ALL.into_iter().filter(|made| match made {
            Made::Summary => self.summary,
            Made::Marked => self.marked,
            Made::Review => self.review && !self.check_missing(),
            Made::First => self.first,
            Made::Transcript => self.transcript,
        })
    }

    pub fn size(&self) -> String {
        if !self.path.exists() {
            return "Audio removed".to_owned();
        }
        let length = self
            .seconds
            .map_or_else(|| "Unknown length".to_owned(), processing::elapsed);
        let size = match self.bytes {
            bytes @ 0..1_000_000 => format!("{} KB", bytes.div_ceil(1_000)),
            bytes => format!("{:.0} MB", bytes as f64 / 1_000_000.0),
        };
        format!("{length} · {size}")
    }

    pub fn stopped_by_itself(&self) -> bool {
        self.stored(STOPPED)
    }

    pub fn begun(&self) -> bool {
        self.transcript || self.stored("Failed") || self.stored(CANCELLED)
    }

    fn stored(&self, start: &str) -> bool {
        self.status
            .as_ref()
            .is_some_and(|words| words.starts_with(start))
    }

    pub fn missing_input(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(|words| words.to_lowercase().contains(MISSING_INPUT_ERROR))
    }

    pub fn state(&self) -> RecordingStatus {
        let c = colors();
        let audio = self.path.exists();
        if self.stored("Failed") {
            status(icons::ERROR, "Failed", c.result.error)
        } else if self.stored(CANCELLED) {
            status(icons::WARN, "Cancelled", c.result.warning)
        } else if self.status.is_some() && (self.bytes == 0 || !audio) {
            status(icons::ERROR, "Audio missing", c.result.error)
        } else if self.status.is_some() {
            status(icons::INFO, "Stopped by itself", c.muted)
        } else if !audio {
            status(icons::WARN, "Files kept", c.result.warning)
        } else if self.warning.is_some() {
            status(icons::WARN, "Processed, with a warning", c.result.warning)
        } else if self.summary {
            status(icons::OK, "Processed", c.result.success)
        } else if self.transcript {
            status(icons::DRAFT, "Partly processed", c.muted)
        } else {
            status(icons::DOCUMENT, "Not processed", c.muted)
        }
    }

    /// The stored reason of the state in plain words, and the recorder's own words.
    pub fn reason(&self) -> Option<(String, Option<String>)> {
        let words = self.status.as_ref()?;
        if let Some(cancelled) = words.strip_prefix("Processing cancelled: ") {
            let step = cancelled.split(". Cancelled.").next().unwrap_or(cancelled);
            let words = match step.strip_prefix("Transcribing part ") {
                Some(tail) => {
                    let part = tail.split('.').next().unwrap_or(tail);
                    format!("Cancelled at part {part}. {}", processing::CONTINUE_ADVICE)
                }
                None => format!("Cancelled during {step}. {}", processing::CONTINUE_ADVICE),
            };
            return Some((words, None));
        }
        if let Some(said) = words.strip_prefix(STOPPED) {
            let plain = plain_recorder_words(said);
            let reason = plain.unwrap_or(said.trim().trim_end_matches('.'));
            return Some((
                format!("Reason: {reason}."),
                plain.map(|_| recorder_said(said)),
            ));
        }
        let detail = words.strip_prefix("Failed: ").unwrap_or(words);
        let words = match detail.split_once(", ").and_then(|(step, rest)| {
            let (elapsed, error) = rest.split_once(". ")?;
            (elapsed.ends_with(" s") || elapsed.ends_with(" min")).then_some((step, elapsed, error))
        }) {
            Some((step, elapsed, error)) => format!(
                "Processing stopped at {}, after {elapsed}. {error}",
                step.replacen(": ", ", ", 1).to_lowercase()
            ),
            None => detail.to_owned(),
        };
        Some((words, None))
    }
}

impl Sessions {
    pub(super) fn poll_recordings(&mut self, ctx: &StateContext) {
        if let Some(live) = &mut self.live {
            live.recorder.poll();
            if live.recorder.finishing() || matches!(live.recorder.health(), Health::Stopped(_)) {
                self.stop_recorder();
                ctx.request_repaint_after(Duration::from_millis(50));
            } else {
                let left = live.recorder.expire().unwrap_or(Duration::from_secs(1));
                ctx.request_repaint_after(left.min(Duration::from_secs(1)));
            }
        }
        if let Some((job, _)) = &mut self.job {
            match job.poll() {
                Some(result) => self.finish_job(result),
                None => ctx.request_repaint_after(Duration::from_millis(250)),
            }
        }
        if let Some((_, _, at)) = self.saved_at {
            if crate::frame_clock::passed(at, SAVED_WORD_FOR) {
                self.saved_at = None;
            } else {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
    }

    /// Once a second: the files that the rows and the alerts show.
    pub(super) fn follow_recordings(&mut self) {
        for alert in &mut self.alerts {
            if let Some(recording) = &mut alert.recording {
                *recording = Recording::read(&recording.path, alert.session);
            }
        }
        let live = self.live.as_ref().map(|live| live.session);
        if self
            .selected
            .is_some_and(|session| live == Some(session) || self.recordings_here(session))
        {
            self.refresh_recordings();
        }
    }

    pub fn refresh_recordings(&mut self) {
        (self.recordings, self.recordings_error) = match (&self.folder, self.selected) {
            (Some(folder), Some(session)) => crate::sessions::read_recordings(folder, session),
            _ => Default::default(),
        };
        let Some(live) = &self.live else { return };
        let path = live.recorder.path();
        if let Some(row) = self.recordings.iter_mut().find(|row| row.path == path) {
            let destination = live.recorder.destination();
            row.name = crate::sessions::file_stem(destination);
            row.title = recording_title(destination);
            self.recordings.sort_by(|a, b| b.name.cmp(&a.name));
        }
    }

    fn recordings_here(&self, session: Uuid) -> bool {
        self.on_page
            && self.selected == Some(session)
            && self.panel_state() == PanelState::Open(Panel::Recordings)
            && self.panel_available()
            && self.reading.is_none()
    }

    fn row_here(&self, session: Uuid, path: &Path) -> bool {
        self.recordings_here(session) && self.recordings.iter().any(|row| row.path == path)
    }

    /// The recorder that no longer saves, when no row on the screen says so.
    pub fn stalled_elsewhere(&self) -> Option<&Live> {
        self.live.as_ref().filter(|live| {
            live.recorder.stalled() && !self.row_here(live.session, live.recorder.path())
        })
    }

    /// The alerts that no row on the screen shows.
    pub fn alerts_elsewhere(&self) -> impl Iterator<Item = (usize, &Alert)> {
        self.alerts.iter().enumerate().filter(|(_, alert)| {
            let recording = alert.recording.as_ref();
            !recording.is_some_and(|recording| self.row_here(alert.session, &recording.path))
        })
    }

    pub fn dismiss_alert(&mut self, index: usize) {
        if index < self.alerts.len() {
            self.alerts.remove(index);
        }
    }

    fn raise(&mut self, kind: AlertKind, session: Uuid, words: String, path: Option<&Path>) {
        self.alerts
            .retain(|old| old.kind.of_recorder() != kind.of_recorder());
        self.alerts.push(Alert {
            kind,
            words,
            session,
            recording: path.map(|path| Recording::read(path, session)),
            said: None,
            problem: None,
        });
    }

    /// The recording that stopped by itself: its row offers to record again.
    pub fn recovers(&self, path: &Path) -> bool {
        match &self.live {
            Some(live) => live.recorder.stalled() && live.recorder.path() == path,
            None => self.alerts.iter().any(|alert| {
                let recording = alert.recording.as_ref();
                alert.kind == AlertKind::Stopped && recording.is_some_and(|row| row.path == path)
            }),
        }
    }

    pub fn recording(&self) -> bool {
        self.live.is_some()
    }

    pub fn recording_label(&self) -> Option<&str> {
        self.live.as_ref().map(|live| live.label.as_str())
    }

    pub fn processing(&self) -> bool {
        self.job.is_some()
    }

    pub fn processing_label(&self) -> Option<String> {
        self.label_of(self.job.as_ref()?.1)
    }

    pub fn job_of(&self, path: &Path) -> Option<&Job> {
        let job = self.job.as_ref().map(|(job, _)| job);
        job.filter(|job| job.recording == path)
    }

    pub fn job_warned(&self) -> bool {
        self.processed.as_ref().is_some_and(|done| done.warned)
    }

    pub fn recording_status(&self) -> Option<RecordingStatus> {
        let c = colors();
        let recorder = &self.live.as_ref()?.recorder;
        Some(match recorder.health() {
            _ if recorder.finishing() && recorder.restarting() => {
                status(icons::BUSY, "Restarting", c.connection.busy)
            }
            _ if recorder.finishing() => status(icons::BUSY, "Stopping", c.connection.busy),
            Health::Stalled | Health::Stopped(_) => {
                status(icons::ERROR, "Not saving audio", c.result.error)
            }
            Health::Silent => status(icons::WARN, "Recording silence", c.result.warning),
            Health::Starting | Health::Hearing => {
                let kind = design::StatusKind::Recording;
                RecordingStatus {
                    icon: kind.icon(),
                    word: "Recording",
                    icon_color: kind.icon_color(),
                    word_color: kind.word_color(),
                }
            }
        })
    }

    pub fn rail_recording_status(&self) -> Option<RecordingStatus> {
        let c = colors();
        if self.live.is_some() {
            return self.recording_status();
        }
        if self.job.is_some() {
            return Some(status(icons::AUDIO, "Processing", c.connection.busy));
        }
        if let Some(alert) = self.alerts.last() {
            let word = match alert.kind {
                AlertKind::Stopped => "Recording stopped",
                AlertKind::Unverified => "Check recording",
                AlertKind::Failed => "Processing failed",
                AlertKind::Cancelled => {
                    return Some(status(icons::WARN, CANCELLED, c.result.warning));
                }
            };
            return Some(status(icons::ERROR, word, c.result.error));
        }
        match &self.processed {
            Some(done) if done.warned => Some(status(icons::WARN, "Processed", c.result.warning)),
            Some(_) => Some(status(icons::OK, "Processed", c.result.success)),
            None => self
                .saved_at
                .is_some()
                .then(|| status(icons::OK, "Recording saved", c.document.saved)),
        }
    }

    pub fn recording_detail(&self) -> Option<String> {
        let word = self.rail_recording_status()?.word;
        Some(match &self.live {
            Some(live) if !matches!(word, "Not saving audio" | "Recording silence") => {
                format!("{word} {}", clock(live.recorder.seconds()))
            }
            _ => word.to_owned(),
        })
    }

    pub fn recording_hover(&self) -> Option<String> {
        if let Some(live) = &self.live {
            if self.recording_silence() {
                let time = clock(live.recorder.seconds());
                return Some(format!("Recording silence · {time} recorded"));
            }
        } else if let Some((job, _)) = &self.job {
            return Some(format!("Processing · {}", job.progress.words()));
        } else if self.alerts.is_empty() && self.job_warned() {
            return Some("Processed, with a warning".to_owned());
        }
        self.recording_detail()
    }

    pub fn recording_silence(&self) -> bool {
        self.live.as_ref().is_some_and(|live| {
            !live.recorder.finishing() && *live.recorder.health() == Health::Silent
        })
    }

    pub fn run_notice(&self) -> Option<&'static str> {
        self.recording_silence()
            .then_some("Recording silence. Check the input in Settings.")
    }

    /// What the microphone does now, beside the state and the time.
    pub fn microphone_words(&self) -> Option<&'static str> {
        let recorder = &self.live.as_ref()?.recorder;
        Some(match recorder.health() {
            _ if recorder.finishing() => "Finishing the file",
            Health::Starting => "Waiting for sound",
            Health::Stalled | Health::Stopped(_) if self.recording_file_gone() => {
                "Check the session folder"
            }
            Health::Stalled | Health::Stopped(_) => "Check the microphone",
            Health::Silent => "Silent for over a minute",
            Health::Hearing if recorder.heard_just_now() => "Hearing sound",
            Health::Hearing => "Quiet",
        })
    }

    pub fn recording_file_gone(&self) -> bool {
        self.folder_missing()
            || self
                .live
                .as_ref()
                .is_some_and(|live| !live.recorder.path().is_file())
    }

    pub fn open_live_recording(&mut self) {
        let row = |session, recording: &Path| (session, Some(recording.to_owned()));
        let target = if let Some(live) = &self.live {
            Some(row(live.session, live.recorder.path()))
        } else if let Some((job, session)) = &self.job {
            Some(row(*session, &job.recording))
        } else if let Some(alert) = self.alerts.last() {
            let recording = alert.recording.as_ref();
            Some((alert.session, recording.map(|row| row.path.clone())))
        } else if let Some(done) = &self.processed {
            Some(row(done.session, &done.recording))
        } else {
            let saved = self.saved_at.as_ref();
            saved.map(|(session, path, _)| row(*session, path))
        };
        if let Some((session, path)) = target {
            self.open_recording(session, path);
        }
    }

    pub fn open_recording(&mut self, session: Uuid, path: Option<PathBuf>) {
        self.wants_sessions_page = true;
        self.open(session);
        if self.selected == Some(session) {
            self.reading = None;
            self.gv_choose_panel(Panel::Recordings);
            self.reveal_recording = path;
        }
    }

    pub fn record_blocked(&self, settings: &ProcessingSettings) -> Option<String> {
        if self.folder.as_ref().is_none_or(|folder| !folder.is_dir()) {
            Some(NO_FOLDER.to_owned())
        } else if let Some(live) = &self.live {
            Some(format!("Stop the recording of {} first.", live.label))
        } else {
            settings.ready_recorder().err().map(str::to_owned)
        }
    }

    pub fn open_processing_settings(&mut self, link: SettingsLink) {
        self.wants_recording_settings = Some(RecordingDestination::Processing(link));
    }

    pub fn choose_recording_input(&mut self) {
        self.wants_recording_settings = Some(RecordingDestination::Input);
    }

    /// Open the question before a recording at the next frame.
    pub fn ask_to_record(&mut self) {
        self.asks_to_record = true;
    }

    pub fn record_request(&self, settings: &ProcessingSettings) -> Option<RecordRequest> {
        let session = self.selected.filter(|_| self.live.is_none())?;
        let owner = if self.running.is_some() {
            self.run_destination()
        } else {
            self.explicit_play()
        };
        Some(RecordRequest {
            session,
            switch_from: owner.filter(|id| *id != session),
            fight: self.running,
            input: settings.input().map(str::to_owned),
        })
    }

    /// The question's words. `dated` tells of a session from an earlier day.
    pub fn record_question(
        &self,
        request: &RecordRequest,
        dated: Option<&str>,
        settings: &ProcessingSettings,
    ) -> Option<String> {
        let label = self.label_of(request.session)?;
        let other = match request.switch_from {
            Some(id) => {
                let active = self.label_of(id).map_or_else(
                    || "the missing session".to_owned(),
                    |name| format!("“{name}”"),
                );
                if request.fight.is_some() {
                    format!(
                        "The fight is in {active}. Record that session or pause the fight before switching to “{label}”."
                    )
                } else {
                    format!(
                        "You are playing {active}. Switching to “{label}” moves play and new notes there."
                    )
                }
            }
            None => match dated {
                Some(dated) => format!("Record “{label}”. {dated}"),
                None => format!("Record “{label}”."),
            },
        };
        Some(format!(
            "{other} Tell everyone first. Microphone: {}. Audio stays in Recordings until you choose Process. Press Ctrl+Shift+R to stop.",
            settings.recording_input_label()
        ))
    }

    pub fn recordings_folder(&self) -> Option<String> {
        let folder = self.folder.as_ref()?.join(crate::sessions::RECORDINGS);
        Some(folder.display().to_string())
    }

    pub fn answer_record_request(
        &mut self,
        settings: &ProcessingSettings,
        shown: &RecordRequest,
        session: Uuid,
    ) {
        if self.record_request(settings).as_ref() != Some(shown)
            || self.gv_note_of(session).is_none()
        {
            return;
        }
        let blocked = self.record_blocked(settings);
        let result = blocked.map_or_else(|| self.start_recording(settings, session), Err);
        if let Err(error) = result {
            self.acts.refuse(error);
        }
    }

    pub fn record_again(
        &mut self,
        settings: &ProcessingSettings,
        session: Uuid,
        ctx: &StateContext,
    ) {
        let result = match &self.live {
            Some(live) if live.session != session || !live.recorder.stalled() => {
                Err("Stop recording first.".to_owned())
            }
            Some(_) if self.recording_file_gone() => {
                Err("Stop recording and check the session folder.".to_owned())
            }
            Some(_) => settings
                .ready_recorder()
                .map_err(str::to_owned)
                .and_then(|_| {
                    self.stop_recording(ctx);
                    self.start_recording(settings, session)
                }),
            None => {
                self.wants_sessions_page = true;
                self.open(session);
                if self.selected == Some(session) {
                    self.ask_to_record();
                    Ok(())
                } else {
                    Err("Finish editing the open note first.".to_owned())
                }
            }
        };
        if let Err(error) = result {
            let words = format!("The recording did not start again. {error}");
            self.raise(AlertKind::Stopped, session, words, None);
        }
    }

    pub fn stop_recording(&mut self, ctx: &StateContext) {
        if let Some(live) = &mut self.live {
            live.recorder.restart_after_stop(None);
        }
        self.stop_recorder();
        ctx.request_repaint_after(Duration::from_millis(50));
    }

    pub(super) fn stop_recorder(&mut self) {
        let Some(mut live) = self.live.take() else {
            return;
        };
        let Some(finished) = live.recorder.try_stop() else {
            self.live = Some(live);
            return;
        };
        let (session, label, path) = (live.session, live.label, finished.path);
        let empty =
            crate::recording::Empty::check(&path).is_some_and(crate::recording::Empty::remove);
        let audio = if empty {
            Some(false)
        } else {
            let layout = crate::recording::Layout::read(&path).ok();
            layout.map(|layout| layout.data_length > 0)
        };
        match (audio, live.recorder.health()) {
            (None, _) => self.raise(AlertKind::Unverified, session, format!("Splat could not verify the recording of “{label}”. Please check the Recordings folder for moved or hidden WAV files."), None),
            (Some(audio), Health::Stopped(said)) => {
                let reason = said.trim_end_matches(['.', '!', '?']);
                let state = Owned::RecordingState { recording: &path };
                owned::write(state, format!("{STOPPED} {reason}.").as_bytes()).ok();
                let kept = if audio { "What it captured is kept." } else { "Nothing was captured." };
                let plain = plain_recorder_words(said);
                let words = match plain {
                    Some(plain) => format!("The recording of “{label}” stopped by itself: {plain}. {kept}"),
                    None => format!("The recording of “{label}” stopped by itself. {kept} {}", recorder_said(said)),
                };
                let said = plain.map(|_| recorder_said(said));
                self.raise(AlertKind::Stopped, session, words, Some(&path));
                if let Some(alert) = self.alerts.last_mut() {
                    alert.said = said;
                }
            }
            (Some(true), _) => {
                self.saved_at = Some((session, path.clone(), crate::frame_clock::now()));
                let words = format!("Recording saved: {}.", recording_title(&path));
                self.acts.say(session, words);
                self.acts.offer("Show recordings", move |sessions: &mut Self| {
                    sessions.open_recording(session, Some(path.clone()));
                });
            }
            (Some(false), _) => {
                self.acts.say(session, format!("Nothing was recorded for “{label}”."));
            }
        }
        self.refresh_recordings();
        if let Some(restart) = finished.restart
            && let Err(error) =
                self.begin_recording(session, restart.tool, restart.input.as_deref())
        {
            let words = format!("The recording did not start again. {error}");
            self.raise(AlertKind::Stopped, session, words, None);
        }
    }

    fn start_recording(
        &mut self,
        settings: &ProcessingSettings,
        session: Uuid,
    ) -> Result<(), String> {
        if let Some(reason) = self.play_blocked(Some(session)) {
            return Err(reason.to_owned());
        }
        let tool = settings.ready_recorder()?;
        let Some(live) = &mut self.live else {
            return self.begin_recording(session, tool, settings.input());
        };
        if live.session != session || !live.recorder.finishing() {
            return Err("Wait for the recorder to finish.".to_owned());
        }
        let input = settings.input().map(str::to_owned);
        let restart = crate::recording::Restart { tool, input };
        live.recorder.restart_after_stop(Some(restart));
        Ok(())
    }

    fn begin_recording(
        &mut self,
        session: Uuid,
        tool: crate::recording::Tool,
        input: Option<&str>,
    ) -> Result<(), String> {
        let folder = self.folder.as_ref().filter(|folder| folder.is_dir());
        let path = new_recording_path(folder.ok_or(NO_FOLDER)?, session);
        let label = self.recording_session_label(session);
        let recorder = Recorder::start(tool, input, path)?;
        self.play_for_activity(session, label.clone());
        self.processed = None;
        self.alerts
            .retain(|alert| !(alert.kind.of_recorder() && alert.session == session));
        self.acts.changed(session);
        self.live = Some(Live {
            session,
            label,
            recorder,
        });
        self.refresh_recordings();
        Ok(())
    }

    fn recording_session_label(&self, session: Uuid) -> String {
        self.label_of(session)
            .unwrap_or_else(|| "this session".to_owned())
    }

    fn recorder_may_write(&self, path: &Path) -> bool {
        self.live.as_ref().is_some_and(|live| {
            let current = live.recorder.path();
            current == path || !current.is_file()
        })
    }

    pub fn can_open_audio(&self, path: &Path) -> bool {
        !self.recorder_may_write(path) && path.is_file()
    }

    pub fn recording_in_use(&self, path: &Path) -> Option<&'static str> {
        let job = self.job.as_ref();
        (self.recorder_may_write(path) || job.is_some_and(|(job, _)| job.recording == path))
            .then_some("This recording is in use.")
    }

    pub fn processing_blocked(
        &self,
        recording: &Recording,
        settings: &ProcessingSettings,
    ) -> Option<ProcessBlock> {
        let words = if !recording.path.exists() {
            "Audio removed. Restore the WAV file to process it."
        } else if self.recorder_may_write(&recording.path) {
            "Stop recording first."
        } else if self.job.is_some() {
            "One recording is processed at a time."
        } else if recording.summary && recording.audio != AudioPlan::TranscriptOnly {
            "Restore the complete raw transcript before processing again."
        } else {
            let link = settings.problem(recording.audio)?;
            return Some(ProcessBlock {
                words: link.words().to_owned(),
                link: Some(link),
            });
        };
        Some(ProcessBlock {
            words: words.to_owned(),
            link: None,
        })
    }

    /// The session's name, and the words that processing sends about it.
    pub fn processing_context(&mut self, session: Uuid, book: &Book) -> Option<(String, String)> {
        let input = self.read_processing_context(session, book);
        let problem = input.as_ref().err().cloned();
        if let Some(problem) = &problem
            && self.recordings_here(session)
        {
            self.acts.refuse(problem.clone());
        }
        for alert in &mut self.alerts {
            if alert.session == session && !alert.kind.of_recorder() {
                alert.problem.clone_from(&problem);
            }
        }
        input.ok()
    }

    fn read_processing_context(
        &self,
        session: Uuid,
        book: &Book,
    ) -> Result<(String, String), String> {
        let note = self.notes.iter().find(|note| note.id == session);
        let unavailable = || {
            let path = note.map(|note| note.path.as_path());
            let name = path
                .or_else(|| self.folder_read.last_path(session))
                .map_or_else(|| "the session note".to_owned(), crate::sessions::path_name);
            format!("Splat cannot open {name}. Check the session folder and try again.")
        };
        let events = recorded_events(book, session);
        if self.selected == Some(session) {
            let draft = self.draft.as_ref();
            let draft = draft
                .filter(|draft| draft.owner() == Some(session))
                .ok_or_else(unavailable)?;
            let file = || crate::sessions::path_name(&draft.path);
            let label = note.map_or_else(file, Note::label);
            let context = recording_context(&label, draft.body.as_str(), &events);
            return Ok((label, context));
        }
        let note = note.ok_or_else(unavailable)?;
        let saved = fs::read_to_string(&note.path)
            .map_err(splat_content::file_fault::on_read(&note.path))?;
        if crate::sessions::note_identity(&note.path, &saved) != Some(session) {
            return Err(format!(
                "{} no longer belongs to this session. Restore the note and try again.",
                crate::sessions::path_name(&note.path)
            ));
        }
        let context = recording_context(&note.label(), body_of(&saved), &events);
        Ok((note.label(), context))
    }

    /// Ask before new results replace those of `path`.
    pub fn ask_to_replace(&mut self, session: Uuid, path: &Path) {
        if self.selected != Some(session) || !self.recordings_here(session) {
            self.open_recording(session, Some(path.to_owned()));
        }
        if self.selected == Some(session) {
            self.confirm_again = Some(Replace::of(path));
        }
    }

    /// The question before new results replace the old ones.
    pub fn replace_question(&self, path: &Path, settings: &ProcessingSettings) -> Option<String> {
        let replace = self.confirm_again.as_ref();
        let replace = replace.filter(|replace| replace.recording() == path)?;
        let gone = if replace.to_trash() {
            "A review or warning that the new result does not have goes to the Trash."
        } else {
            "This disk has no Trash, so a review or warning that the new result does not have is deleted for good. You cannot undo this."
        };
        Some(format!(
            "This sends the raw transcript and {RECORDED_CONTEXT} from the current draft to {} for two passes. The audio is not sent again. It replaces the summary, first pass, final transcript and review. {gone} Events you added stay on the Timeline.",
            processing_llm(settings)
        ))
    }

    /// Process the recording that the DM saw: `shown.audio` is what the page said it sends.
    pub fn process_recording(
        &mut self,
        ctx: &StateContext,
        session: Uuid,
        shown: &Recording,
        settings: &ProcessingSettings,
        book: &Book,
    ) {
        let recording = Recording::read(&shown.path, session);
        if let Some(block) = self.processing_blocked(&recording, settings) {
            self.acts.refuse(block.words);
            return;
        }
        let asked = self.confirm_again.take();
        let replace = asked.filter(|replace| replace.recording() == recording.path);
        if recording.summary && replace.is_none() {
            self.ask_to_replace(session, &recording.path);
            return;
        }
        if recording.audio != shown.audio {
            self.refresh_recordings();
            return;
        }
        let Some((note, context)) = self.processing_context(session, book) else {
            return;
        };
        let path = &recording.path;
        owned::remove(Owned::RecordingState { recording: path }).ok();
        self.forget_job_of(path);
        let campaign = self.campaign_name();
        let job = processing::start(
            ctx,
            Request {
                recording: path.clone(),
                config: settings.in_use().clone(),
                context,
                speech_hint: format!(
                    "A Dungeons & Dragons session at the table. {note}, in the campaign {campaign}."
                ),
                speech_key: None,
                llm_key: None,
                codex_program: "codex".into(),
                replace,
            },
            recording.audio,
            settings.key_loader(recording.audio),
        );
        self.processed = None;
        self.job = Some((job, session));
    }

    pub fn cancel_processing(&mut self) {
        if let Some((job, _)) = &self.job {
            job.cancel();
        }
    }

    fn forget_job_of(&mut self, path: &Path) {
        self.alerts.retain(|alert| {
            alert.kind.of_recorder() || alert.recording.as_ref().is_none_or(|row| row.path != path)
        });
    }

    pub(super) fn finish_job(&mut self, result: Result<Option<String>, String>) {
        let Some((job, session)) = self.job.take() else {
            return;
        };
        let recording = job.recording.clone();
        let state = Owned::RecordingState {
            recording: &recording,
        };
        let label = self.recording_session_label(session);
        match result {
            Ok(warning) => {
                owned::remove(state).ok();
                let warned = warning.is_some();
                if !warned {
                    self.acts.say(session, format!("“{label}” is processed. Read the result, and add the events you want to the Timeline."));
                }
                self.processed = Some(Processed {
                    session,
                    recording,
                    warned,
                });
            }
            Err(error) => {
                let (kind, status, words) = if error == processing::CANCELLED {
                    let words = format!("{CANCELLED}. {}", processing::CONTINUE_ADVICE);
                    (AlertKind::Cancelled, CANCELLED, words)
                } else {
                    let words =
                        format!("Processing “{label}” failed. What is done is kept. {error}");
                    (AlertKind::Failed, "Failed", words)
                };
                let progress = job.progress.words();
                owned::write(state, format!("{status}: {progress}. {error}").as_bytes()).ok();
                self.raise(kind, session, words, Some(&recording));
            }
        }
        if self.selected == Some(session) {
            self.refresh_recordings();
        }
    }

    /// Add a marked event to the Timeline, if the recording still says it.
    pub fn add_marked(&mut self, path: &Path, suggestion: &Suggestion, book: &mut Book) {
        if suggestion.text(path).is_none() {
            self.recording_changed();
        } else if book.unreadable().is_none()
            && book.add_marker(
                &suggestion.source,
                self.added_to_name(Some(suggestion.source.session))
                    .as_deref(),
            )
        {
            self.event_act = book.acts.newest_first().next().map(|act| act.id);
            book.save();
        }
    }

    fn recording_changed(&mut self) {
        self.refresh_recordings();
        self.acts
            .refuse("The recording changed. Read its events again.");
    }

    /// Read the transcript at a marked event.
    pub fn read_marked(&mut self, path: &Path, suggestion: &Arc<Suggestion>) {
        match suggestion.text(path) {
            Some(text) => self.open_reading(path, suggestion.made, Ok(text), Some(suggestion)),
            None => self.recording_changed(),
        }
    }

    /// Read what processing made, near the time that the open text shows.
    pub fn read_made(&mut self, path: &Path, made: Made) {
        let time = self.reading.as_ref().and_then(|reading| {
            part_seconds(&reading.parts[reading.part].0).filter(|_| reading.recording == path)
        });
        let file = made.path(path);
        let text = fs::read_to_string(&file).map_err(splat_content::file_fault::on_read(&file));
        self.open_reading(path, made, text, None);
        if let (Some(time), Some(reading)) = (time, &mut self.reading) {
            let parts = reading.parts.iter().enumerate();
            let near = parts
                .filter_map(|(part, (at, _))| Some((part_seconds(at)?.abs_diff(time), part)))
                .min();
            reading.show(near.map_or(0, |(_, part)| part), None);
        }
    }

    fn open_reading(
        &mut self,
        path: &Path,
        made: Made,
        text: Result<String, String>,
        at: Option<&Arc<Suggestion>>,
    ) {
        let (text, mut error) = match text {
            Ok(text) => (text, None),
            Err(error) => (String::new(), Some(error)),
        };
        let (body, marker_ranges) = timeline::markers_for_reading_with_ranges(body_of(&text));
        if error.is_none() && body.trim().is_empty() {
            error = Some(format!("{} has no text.", made.path(path).display()));
        }
        let mut reading = Reading {
            recording: path.to_owned(),
            title: recording_title(path),
            made,
            summary: (made == Made::Summary && error.is_none())
                .then(|| crate::sessions::nested_in_note(body.trim())),
            error,
            short_of: (made == Made::Transcript)
                .then(|| processing::transcript_short_of(path))
                .flatten(),
            parts: parts_of(&body),
            full_text: body.into(),
            part: 0,
            body: "".into(),
            marker: None,
            fresh: true,
            marker_ranges,
        };
        let marker = at.and_then(|suggestion| {
            let range = reading.marker_ranges.get(suggestion.nth)?;
            let (part, offset) = reading.part_at(range.start)?;
            Some((part, (suggestion.clone(), offset)))
        });
        match marker {
            Some((part, marker)) => reading.show(part, Some(marker)),
            None => reading.show(0, None),
        }
        self.reading = Some(reading);
    }

    pub fn read_part(&mut self, part: usize) {
        if let Some(reading) = &mut self.reading
            && part < reading.parts.len()
        {
            reading.show(part, None);
        }
    }

    /// Show the passage at a byte of the full text: the marker there, or the file and the
    /// bytes to mark in it.
    pub fn read_match(&mut self, byte: usize) -> Option<(PathBuf, std::ops::Range<usize>)> {
        let reading = self.reading.as_mut()?;
        let (part, offset) = reading.part_at(byte)?;
        let nth = |range: &std::ops::Range<usize>| range.contains(&byte);
        let marker = reading.marker_ranges.iter().position(nth).and_then(|nth| {
            let mut rows = self.recordings.iter();
            let row = rows.find(|row| row.path == reading.recording)?;
            let mut markers = row.markers.iter();
            let found = markers.find(|found| found.made == reading.made && found.nth == nth)?;
            let start = offset.checked_sub(byte - reading.marker_ranges[nth].start)?;
            Some((found.clone(), start))
        });
        reading.show(part, marker);
        if reading.marker.is_some() {
            return None;
        }
        let at = place_in_body(&reading.parts[part].1, &reading.body, offset);
        let end = at + reading.body.get(at..)?.chars().next()?.len_utf8();
        Some((reading.made.path(&reading.recording), at..end))
    }

    pub fn summary_to_notes(&mut self) {
        let reading = self.reading.as_ref();
        if let Some(summary) = reading.and_then(|reading| reading.summary.clone()) {
            self.add_to_note(&summary, "Recording summary".to_owned());
        }
    }

    pub fn ask_to_delete_recording(&mut self, path: &Path) {
        match self.recording_in_use(path) {
            Some(reason) => self.acts.refuse(reason),
            None => self.confirm_delete = Some(RecordingShown::of(path)),
        }
    }

    pub fn delete_recording(&mut self) {
        let Some(shown) = self.confirm_delete.take() else {
            return;
        };
        if let Some(reason) = self.recording_in_use(&shown.path) {
            self.acts.refuse(reason);
            return;
        }
        self.reading = None;
        let deleted = crate::sessions::delete_recording(&shown);
        if !shown.path.exists() {
            self.forget_job_of(&shown.path);
            self.processed.take_if(|done| done.recording == shown.path);
        }
        match (deleted, self.selected) {
            (Err(why), _) => self.acts.refuse(why),
            (Ok(words), Some(session)) => self.acts.say(session, words),
            (Ok(_), None) => {}
        }
        self.refresh_recordings();
    }
}
