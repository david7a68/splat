//! The recorder, the processing job, and the recordings of the open session.
use super::*;
use crate::processing::{AudioPlan, Replace};
use crate::sessions::{RecordingShown, Suggestion};

const MISSING_INPUT_ERROR: &str = "no such device";
const STOPPED: &str = "Stopped by itself:";
const CANCELLED: &str = "Processing cancelled";
const RECORDED_CONTEXT: &str = "the recorded session’s name, notes and events";
const NO_FOLDER: &str = "Session folder is gone. Edit the session folder before recording.";
const DRAFT_WARNING: &str = "> This is a draft from an LLM. Check it against your own memory.\n";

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

/// How the last recording or job ended.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Saved,
    Stopped,
    Unverified,
    Processed,
    Warned,
    Failed,
    Cancelled,
}

impl Ended {
    fn of_recorder(self) -> bool {
        matches!(self, Self::Saved | Self::Stopped | Self::Unverified)
    }

    pub fn needs_dm(self) -> bool {
        !matches!(self, Self::Saved | Self::Processed | Self::Warned)
    }

    /// The status with a short word for the list, and the whole words.
    pub(super) fn status(self) -> (RecordingStatus, String) {
        let c = colors();
        let (icon, word, words, color) = match self {
            Self::Saved => (icons::OK, "Saved", "Recording saved", c.document.saved),
            Self::Processed => (icons::OK, "Processed", "Processed", c.result.success),
            Self::Warned => {
                let words = "Processed, with a warning";
                (icons::WARN, "Processed", words, c.result.warning)
            }
            Self::Cancelled => (icons::WARN, "Cancelled", CANCELLED, c.result.warning),
            Self::Failed => (icons::ERROR, "Failed", "Processing failed", c.result.error),
            Self::Stopped => (icons::ERROR, "Stopped", "Recording stopped", c.result.error),
            Self::Unverified => (icons::ERROR, "Stopped", "Check recording", c.result.error),
        };
        (status(icon, word, color), words.to_owned())
    }
}

pub struct Notice {
    pub kind: Ended,
    pub words: String,
    pub session: Uuid,
    pub recording: Option<PathBuf>,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordRequest {
    pub session: Uuid,
    pub switch_from: Option<Uuid>,
    pub fight: Option<Uuid>,
    input: Option<String>,
}

pub struct ProcessBlock {
    pub words: String,
    pub link: Option<SettingsLink>,
}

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
    pub body: Arc<str>,
    /// Words to show in `body`, after a jump.
    pub passage: Option<std::ops::Range<usize>>,
    pub fresh: bool,
    places: [Option<usize>; 5],
}

impl Reading {
    fn show(&mut self, part: usize) {
        let (time, text) = &self.parts[part];
        let mut body = text.replace(DRAFT_WARNING, "");
        if self.parts.len() > 1
            && let Some(rest) = body.trim_start().strip_prefix(&format!("## {time}"))
            && rest.starts_with('\n')
        {
            body = rest.trim_start().to_owned();
        }
        (self.part, self.body) = (part, body.into());
        (self.passage, self.fresh) = (None, true);
    }

    fn show_byte(&mut self, byte: usize) {
        let Some((part, offset)) = self.part_at(byte) else {
            return;
        };
        self.show(part);
        let rest = &self.parts[part].1[offset..];
        let hidden = rest.matches(DRAFT_WARNING).count() * DRAFT_WARNING.len();
        let at = self.body.len().saturating_sub(rest.len() - hidden);
        let first = self.body.get(at..).and_then(|rest| rest.chars().next());
        self.passage = first.map(|first| at..at + first.len_utf8());
    }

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

fn stop_reason(said: &str) -> &str {
    let said = said.trim().trim_end_matches(['.', '!', '?']);
    plain_recorder_words(said).unwrap_or(said)
}

pub(super) fn recording_context(label: &str, body: &str, events: &[String]) -> String {
    format!(
        "{label}\n\n{}\n\nEvents the DM already recorded:\n{}",
        crate::sessions::shareable_words(body),
        events.join("\n")
    )
}

fn processed_key(session: Uuid) -> String {
    format!("processed:{session}")
}

pub fn processing_llm(settings: &ProcessingSettings) -> String {
    let config = settings.in_use();
    if config.provider == processing::Provider::CodexCli {
        format!("Codex ({})", config.llm_model.trim())
    } else {
        processing::host(&config.llm_url)
    }
}

pub fn recording_destination(settings: &ProcessingSettings, plan: AudioPlan) -> String {
    let review = format!(
        "{} receives the raw transcript, any saved first pass (unchecked) and {RECORDED_CONTEXT} (notes from the current draft).",
        processing_llm(settings),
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
        self.transcript || self.job_ended()
    }

    pub fn can_continue(&self) -> bool {
        !self.summary || self.job_ended()
    }

    fn job_ended(&self) -> bool {
        self.stored("Failed") || self.stored(CANCELLED)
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

    pub fn reason(&self) -> Option<String> {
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
            return Some(words);
        }
        if let Some(said) = words.strip_prefix(STOPPED) {
            return Some(format!("Reason: {}.", stop_reason(said)));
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
        Some(words)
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
    }

    pub(super) fn follow_recordings(&mut self) {
        let seen = |notice: &Notice| {
            let row = notice.recording.as_ref();
            row.is_some_and(|row| self.row_here(notice.session, row))
        };
        let mut notices = self.notices.iter();
        let saved = notices.position(|notice| notice.kind == Ended::Saved && seen(notice));
        if let Some(at) = saved {
            self.notices.remove(at);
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

    pub fn stalled_elsewhere(&self) -> Option<&Live> {
        self.live.as_ref().filter(|live| {
            live.recorder.stalled() && !self.row_here(live.session, live.recorder.path())
        })
    }

    pub fn notices_elsewhere(&self) -> impl Iterator<Item = &Notice> {
        self.notices.iter().filter(|notice| {
            let row = notice.recording.as_ref();
            notice.kind.needs_dm() && !row.is_some_and(|row| self.row_here(notice.session, row))
        })
    }

    pub fn dismiss_notice(&mut self, words: &str) {
        self.notices.retain(|notice| notice.words != words);
    }

    fn raise(&mut self, kind: Ended, session: Uuid, words: String, path: Option<&Path>) {
        self.notices
            .retain(|old| old.kind.of_recorder() != kind.of_recorder());
        self.notices.push(Notice {
            kind,
            words,
            session,
            recording: path.map(Path::to_owned),
        });
    }

    /// The notice for the rail: first what needs the DM.
    fn notice(&self) -> Option<&Notice> {
        let mut last = self.notices.iter().rev();
        last.find(|notice| notice.kind.needs_dm())
            .or(self.notices.last())
    }

    pub fn recovers(&self, path: &Path) -> bool {
        match &self.live {
            Some(live) => live.recorder.stalled() && live.recorder.path() == path,
            None => self.notices.iter().any(|notice| {
                notice.kind == Ended::Stopped && notice.recording.as_deref() == Some(path)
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
        self.notices
            .iter()
            .any(|notice| notice.kind == Ended::Warned)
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

    pub fn recording_line(&self) -> Option<(RecordingStatus, String, String)> {
        let c = colors();
        let line = |state: RecordingStatus, words: String| (state, state.word.to_owned(), words);
        if let Some(live) = &self.live {
            let state = self.recording_status()?;
            let time = clock(live.recorder.seconds());
            return Some(match state.word {
                "Not saving audio" => line(state, state.word.to_owned()),
                "Recording silence" => line(state, format!("{} · {time} recorded", state.word)),
                word => (state, format!("{word} {time}"), format!("{word} {time}")),
            });
        }
        if let Some((job, _)) = &self.job {
            let state = status(icons::AUDIO, "Processing", c.connection.busy);
            let words = format!("Processing · {}", job.progress.words());
            return Some(line(state, words));
        }
        let kind = self.notice()?.kind;
        let (state, words) = kind.status();
        let short = kind == Ended::Warned;
        let shown = if short { state.word } else { &words };
        Some((state, shown.to_owned(), words))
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
        } else {
            let notice = self.notice();
            notice.map(|notice| (notice.session, notice.recording.clone()))
        };
        self.notices.retain(|notice| notice.kind.needs_dm());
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
            input: settings.in_use().input.as_deref().map(str::to_owned),
        })
    }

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

    pub fn record_again(&mut self, settings: &ProcessingSettings, ctx: &StateContext) {
        let Some(live) = &self.live else {
            self.asks_to_record = true;
            return;
        };
        let session = live.session;
        let result = if !live.recorder.stalled() {
            Err("Stop recording first.".to_owned())
        } else if self.recording_file_gone() {
            Err("Stop recording and check the session folder.".to_owned())
        } else {
            let ready = settings.ready_recorder().map_err(str::to_owned);
            ready.and_then(|_| {
                self.stop_recording(ctx);
                self.start_recording(settings, session)
            })
        };
        if let Err(why) = result {
            self.acts.refuse(why);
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
            (None, _) => self.raise(Ended::Unverified, session, format!("Splat could not verify the recording of “{label}”. Please check the Recordings folder for moved or hidden WAV files."), None),
            (Some(audio), Health::Stopped(said)) => {
                let state = Owned::RecordingState { recording: &path };
                let status = said.trim_end_matches(['.', '!', '?']);
                owned::write(state, format!("{STOPPED} {status}.").as_bytes()).ok();
                let kept = if audio { "What it captured is kept." } else { "Nothing was captured." };
                let next = if self.folder_missing() {
                    "Check the session folder before recording again."
                } else if said.to_lowercase().contains(MISSING_INPUT_ERROR) {
                    "Choose an input, then record again."
                } else {
                    "Check the microphone, then record again."
                };
                let reason = stop_reason(said);
                let words = format!("The recording of “{label}” stopped by itself: {reason}. {kept} {next}");
                self.raise(Ended::Stopped, session, words, Some(&path));
            }
            (Some(true), _) => {
                let words = format!("Recording saved: {}.", recording_title(&path));
                self.acts.say(session, words.clone());
                self.raise(Ended::Saved, session, words, Some(&path));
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
            self.raise(Ended::Stopped, session, words, None);
        }
    }

    pub(super) fn start_recording(
        &mut self,
        settings: &ProcessingSettings,
        session: Uuid,
    ) -> Result<(), String> {
        if let Some(reason) = self.play_blocked(Some(session)) {
            return Err(reason.to_owned());
        }
        let tool = settings.ready_recorder()?;
        let Some(live) = &mut self.live else {
            return self.begin_recording(session, tool, settings.in_use().input.as_deref());
        };
        if live.session != session || !live.recorder.finishing() {
            return Err("Wait for the recorder to finish.".to_owned());
        }
        let input = settings.in_use().input.as_deref().map(str::to_owned);
        let restart = crate::recording::Restart { tool, input };
        live.recorder.restart_after_stop(Some(restart));
        Ok(())
    }

    pub(super) fn begin_recording(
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
        self.notices.retain(|notice| {
            notice.kind.needs_dm() && !(notice.kind.of_recorder() && notice.session == session)
        });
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

    pub fn processing_context(&mut self, book: &Book) -> Option<(String, String)> {
        let session = self.selected?;
        let Some(draft) = &self.draft else {
            let why = "Splat cannot open the session note. Check the session folder and try again.";
            self.acts.refuse(why);
            return None;
        };
        let file = || crate::sessions::path_name(&draft.path);
        let label = self.label_of(session).unwrap_or_else(file);
        let events = recorded_events(book, session);
        let context = recording_context(&label, draft.body.as_str(), &events);
        Some((label, context))
    }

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

    pub fn process_recording(
        &mut self,
        ctx: &StateContext,
        shown: &Recording,
        settings: &ProcessingSettings,
        book: &Book,
    ) {
        let Some(session) = self.selected else {
            return;
        };
        let recording = Recording::read(&shown.path, session);
        if let Some(block) = self.processing_blocked(&recording, settings) {
            self.acts.refuse(block.words);
            return;
        }
        let asked = self.confirm_again.take();
        let replace = asked.filter(|replace| replace.recording() == recording.path);
        if !recording.can_continue() && replace.is_none() {
            self.confirm_again = Some(Replace::of(&recording.path));
            return;
        }
        if recording.audio != shown.audio {
            self.refresh_recordings();
            return;
        }
        let Some((note, context)) = self.processing_context(book) else {
            return;
        };
        let path = &recording.path;
        owned::remove(Owned::RecordingState { recording: path }).ok();
        self.forget_notices_of(path);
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
        self.job = Some((job, session));
    }

    pub fn cancel_processing(&mut self) {
        if let Some((job, _)) = &self.job {
            job.cancel();
        }
    }

    /// What the recording said before this act is over.
    fn forget_notices_of(&mut self, path: &Path) {
        if let Some(session) = self.selected {
            self.acts.changed(processed_key(session));
        }
        self.notices
            .retain(|notice| notice.recording.as_deref() != Some(path));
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
                let words = format!(
                    "“{label}” is processed. Read the result, and add the events you want to the Timeline."
                );
                let kind = match warning {
                    Some(_) => Ended::Warned,
                    None => {
                        self.acts.say(processed_key(session), words.clone());
                        Ended::Processed
                    }
                };
                self.raise(kind, session, words, Some(&recording));
            }
            Err(error) => {
                let (kind, status, words) = if error == processing::CANCELLED {
                    let words = format!("{CANCELLED}. {}", processing::CONTINUE_ADVICE);
                    (Ended::Cancelled, CANCELLED, words)
                } else {
                    let words =
                        format!("Processing “{label}” failed. What is done is kept. {error}");
                    (Ended::Failed, "Failed", words)
                };
                let progress = job.progress.words();
                owned::write(state, format!("{status}: {progress}. {error}").as_bytes()).ok();
                self.raise(kind, session, words, Some(&recording));
            }
        }
        if let Some(reading) = &mut self.reading {
            reading.places = Default::default();
        }
        if self.selected == Some(session) {
            self.refresh_recordings();
        }
    }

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

    pub fn read_marked(&mut self, path: &Path, suggestion: &Suggestion) {
        let Some(text) = suggestion.text(path) else {
            return self.recording_changed();
        };
        let (mut reading, markers) = Self::reading_of(path, suggestion.made, Ok(text));
        if let Some(marker) = markers.get(suggestion.nth) {
            reading.show_byte(marker.start);
        }
        self.reading = Some(reading);
    }

    pub fn read_made(&mut self, path: &Path, made: Made) {
        let left = self.reading.take().filter(|left| left.recording == path);
        let file = made.path(path);
        let text = fs::read_to_string(&file).map_err(splat_content::file_fault::on_read(&file));
        let (mut reading, _) = Self::reading_of(path, made, text);
        if let Some(left) = left {
            reading.places = left.places;
            reading.places[left.made as usize] = Some(left.part);
            if let Some(kept) = reading.places[made as usize].filter(|at| *at < reading.parts.len())
            {
                reading.show(kept);
                reading.fresh = false;
            } else if let Some(time) = part_seconds(&left.parts[left.part].0) {
                let parts = reading.parts.iter().enumerate();
                let near = parts
                    .filter_map(|(part, (at, _))| Some((part_seconds(at)?.abs_diff(time), part)))
                    .min();
                reading.show(near.map_or(0, |(_, part)| part));
            }
        }
        self.reading = Some(reading);
    }

    fn reading_of(
        path: &Path,
        made: Made,
        text: Result<String, String>,
    ) -> (Reading, Vec<std::ops::Range<usize>>) {
        let (text, mut error) = match text {
            Ok(text) => (text, None),
            Err(error) => (String::new(), Some(error)),
        };
        let (body, markers) = timeline::markers_for_reading_with_ranges(body_of(&text));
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
            passage: None,
            fresh: true,
            places: Default::default(),
        };
        reading.show(0);
        (reading, markers)
    }

    pub fn read_part(&mut self, part: usize) {
        if let Some(reading) = &mut self.reading
            && part < reading.parts.len()
        {
            reading.show(part);
        }
    }

    pub fn read_match(&mut self, byte: usize) {
        if let Some(reading) = &mut self.reading {
            reading.show_byte(byte);
        }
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
            self.forget_notices_of(&shown.path);
        }
        match (deleted, self.selected) {
            (Err(why), _) => self.acts.refuse(why),
            (Ok(words), Some(session)) => self.acts.say(session, words),
            (Ok(_), None) => {}
        }
        self.refresh_recordings();
    }
}
