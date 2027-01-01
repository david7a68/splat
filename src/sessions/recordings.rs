//! The recorder, the processing job, and the recordings of the open session.
use super::*;
use crate::processing::{AudioPlan, JobUpdate, ProcessingPlan, Replace};
use crate::sessions::clip::{CANCELLED, FAILED, NO_MICROPHONE};
use crate::sessions::{Made, RecordingShown, Suggestion};

const RECORDED_CONTEXT: &str = "the recorded session’s name, notes and events";
const SILENCE_ADVICE: &str = "Check mute. Speak into the mic.";
const NO_FOLDER: &str = "Session folder is gone. Edit the session folder before recording.";

pub struct Live {
    pub session: Uuid,
    pub label: String,
    pub recorder: Recorder,
}

impl Live {
    pub fn length(&self) -> String {
        processing::elapsed(self.recorder.seconds())
    }

    pub fn restart_question(&self, settings: &ProcessingSettings) -> String {
        consent(&format!("Record “{}” in a new file?", self.label), settings)
    }
}

fn consent(subject: &str, settings: &ProcessingSettings) -> String {
    format!(
        "{subject} Ask everyone first. Start only if everyone agrees. Microphone: {}. Audio stays in Recordings until you choose Process. Press Ctrl+Shift+R to stop.",
        settings.recording_input_label()
    )
}

/// How a recording or its job ended. It belongs to that recording, and ends by an act on it, by
/// a new job of it, or, when nothing waits for the DM, when its row is on the screen.
pub struct Notice {
    pub clip: Clip,
    pub words: String,
    pub session: Uuid,
    pub subject: String,
    /// A failed start belongs to the session. It has no recording to dismiss or replace.
    pub recording: Option<PathBuf>,
    /// Some only while a complete list lacks the row. Count requested checks, not background scans.
    missing_checks: Option<usize>,
    /// Keep the reason until the row can read it from its status file.
    pending_status: Option<String>,
}

impl Notice {
    pub fn missing(&self) -> bool {
        self.missing_checks.is_some()
    }

    fn on_row(&self, page: &Sessions) -> bool {
        self.recording
            .as_deref()
            .is_some_and(|path| page.row_here(self.session, path))
    }

    pub fn banner(&self) -> (&'static str, String) {
        let (Some(path), Some(checks)) = (&self.recording, self.missing_checks) else {
            return ("Open in Session", self.words.clone());
        };
        let words = if self.clip == Clip::Check {
            // The verification warning already gives the path to the private WAV.
            self.words.clone()
        } else {
            let reason = processing::without_retry_advice(&self.words);
            format!(
                "{reason} Splat could not find {}. Restore the recording and check again.",
                path.display()
            )
        };
        let words = match checks {
            0 => words,
            _ => format!("Check {checks} complete. {words}"),
        };
        ("Check again", words)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordRequest {
    pub session: Uuid,
    pub switch_from: Option<Uuid>,
    pub fight: Option<Uuid>,
    input: Option<String>,
}

/// Why a recording cannot be processed, and the setting to change.
pub type ProcessBlock = (String, Option<SettingsLink>);

/// How to place the text when the reader opens a result or changes part.
pub enum ReadingScroll {
    Reset,
    Keep,
    Appended,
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
    pub opening: Option<ReadingScroll>,
    markers: Vec<(std::ops::Range<usize>, timeline::Marker)>,
    /// The marker that the DM jumped to, and the words of `body` before and after its own.
    marked: Option<(usize, [Arc<str>; 2])>,
    places: [Option<ReadingPlace>; Made::ALL.len()],
}

#[derive(Clone, Copy)]
struct ReadingPlace {
    part: usize,
    time: Option<u32>,
}

impl Reading {
    fn place(&self) -> ReadingPlace {
        let part = self.part;
        let time = part_seconds(&self.parts[part].0);
        ReadingPlace { part, time }
    }

    fn near(&mut self, time: Option<u32>) {
        if let Some(time) = time {
            let parts = self.parts.iter().enumerate();
            let near = parts
                .filter_map(|(part, (at, _))| Some((part_seconds(at)?.abs_diff(time), part)))
                .min();
            self.show(near.map_or(0, |(_, part)| part), ReadingScroll::Reset);
        }
    }

    fn show(&mut self, part: usize, scroll: ReadingScroll) {
        let (time, text) = &self.parts[part];
        let mut body = text.as_str();
        if self.parts.len() > 1
            && let Some(rest) = body.trim_start().strip_prefix(&format!("## {time}"))
            && rest.starts_with('\n')
        {
            body = rest.trim_start();
        }
        (self.part, self.body) = (part, body.into());
        (self.passage, self.marked, self.opening) = (None, None, Some(scroll));
    }

    fn show_byte(&mut self, byte: usize) {
        let nth = (self.markers.iter()).position(|(words, _)| words.contains(&byte));
        let words = nth.map_or(byte..byte, |nth| self.markers[nth].0.clone());
        let Some((part, offset)) = self.part_at(words.start) else {
            return;
        };
        self.show(part, ReadingScroll::Reset);
        let rest = &self.parts[part].1[offset..];
        let at = self.body.len().saturating_sub(rest.len());
        let first = self.body.get(at..).and_then(|rest| rest.chars().next());
        self.passage = first.map(|first| at..at + first.len_utf8());
        self.marked = nth.and_then(|nth| {
            let after = self.body.get(at + words.len()..)?;
            Some((nth, [self.body.get(..at)?.into(), after.into()]))
        });
    }

    /// The event of the marker that the DM jumped to, while `row` still lists it as it is read here.
    pub fn marked<'a>(
        &'a self,
        row: &'a Recording,
    ) -> Option<(&'a [Arc<str>; 2], &'a Arc<Suggestion>)> {
        let (nth, sides) = self.marked.as_ref()?;
        let marker = &self.markers[*nth].1;
        let found = row.markers.iter().find(|found| {
            (found.made, found.nth) == (self.made, *nth) && found.source.marker == *marker
        })?;
        Some((sides, found))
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

fn stop_reason(said: &str) -> String {
    let known = [
        ("no such device", NO_MICROPHONE),
        (
            "device or resource busy",
            "another program is using the microphone",
        ),
        (
            "permission denied",
            "the system did not let Splat use the microphone",
        ),
    ];
    let words = said.to_lowercase();
    let known = known.iter().find(|(said, _)| words.contains(said));
    let own = || said.trim().trim_end_matches(['.', '!', '?']);
    known.map_or_else(own, |(_, plain)| plain).to_owned()
}

pub(super) fn recording_context(label: &str, body: &str, events: &[String]) -> String {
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

fn replacement_destination(settings: &ProcessingSettings) -> String {
    format!(
        "This sends the raw transcript and {RECORDED_CONTEXT} from the current draft to {} for two passes. The audio is not sent again.",
        processing_llm(settings)
    )
}

pub fn recording_destination(settings: &ProcessingSettings, plan: ProcessingPlan) -> String {
    if plan.replacing() {
        return replacement_destination(settings);
    }
    let service = processing_llm(settings);
    let first = if plan.uses_first_pass() {
        "the saved first pass (unchecked)"
    } else {
        "any saved first pass (none saved)"
    };
    let review = format!(
        "{service} gets the raw transcript.\nIt also gets {first}, the session name, current draft notes and events."
    );
    let audio = match plan.audio {
        AudioPlan::TranscriptOnly => return format!("{review}\nThe audio is not sent again."),
        AudioPlan::Remaining { first, total } => {
            format!("audio parts {first} to {total}")
        }
        AudioPlan::All => "all audio".to_owned(),
    };
    let config = settings.in_use();
    let prompt = if processing::accepts_prompt(&config.speech_model) {
        format!(
            "\nEach audio part includes session and campaign names and up to {} characters of earlier transcript text.",
            processing::SPEECH_PROMPT_CHARACTERS
        )
    } else {
        String::new()
    };
    let speech = processing::host(&config.speech_url);
    format!("{speech} gets {audio}.\n{review}{prompt}")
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
                JobUpdate::Done(result) => return self.finish_job(result),
                JobUpdate::TranscriptSaved => {
                    if self
                        .reading
                        .as_ref()
                        .is_some_and(|reading| reading.made == Made::Transcript)
                    {
                        let path = job.recording.clone();
                        self.refresh_reading(&path);
                    }
                }
                JobUpdate::Pending => {}
            }
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    pub(super) fn follow_recordings(&mut self) {
        let mut notices = std::mem::take(&mut self.notices);
        notices.retain(|notice| notice.clip.needs_dm() || !notice.on_row(self));
        self.notices = notices;
        let live = self.live.as_ref().map(|live| live.session);
        if let Some(session) = self.selected
            && (live == Some(session) || self.recordings_here(session))
        {
            self.refresh_recordings();
        }
    }

    pub fn refresh_recordings(&mut self) {
        (self.recordings, self.recordings_error) = match (&self.folder, self.selected) {
            (Some(folder), Some(session)) => {
                crate::sessions::clip::read_recordings(folder, session, self.campaign.as_ref())
            }
            _ => Default::default(),
        };
        if self.confirm_again.is_some()
            && !self
                .recordings
                .iter()
                .any(|row| self.replacement(row).is_some())
        {
            self.confirm_again = None;
        }
        let mut notices: HashMap<_, _> = self
            .notices
            .iter_mut()
            .filter(|notice| Some(notice.session) == self.selected)
            .filter_map(|notice| {
                let path = notice.recording.clone()?;
                Some((path, notice))
            })
            .collect();
        for row in &mut self.recordings {
            if let Some(notice) = notices.remove(&row.path) {
                notice.missing_checks = None;
                let status = &mut notice.pending_status;
                if row.status == *status {
                    *status = None;
                } else if status.is_some() {
                    row.clip = notice.clip;
                    row.status.clone_from(status);
                }
            }
        }
        for notice in notices.into_values() {
            notice.missing_checks = self
                .recordings_error
                .is_none()
                .then_some(notice.missing_checks.unwrap_or_default());
        }
        self.check_recording_target();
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
        self.recordings_here(session)
            && self.recording_rows.borrow().contains(path)
            && self.recordings.iter().any(|row| row.path == path)
    }

    /// What `row` does now, else what its files say.
    pub fn clip_of(&self, row: &Recording) -> Clip {
        match &self.live {
            Some(live) if live.recorder.path() == row.path => self.live_clip().unwrap_or(row.clip),
            _ if self.job_of(&row.path).is_some() => Clip::Processing,
            _ => row.clip,
        }
    }

    pub fn stalled_elsewhere(&self) -> Option<&Live> {
        self.live.as_ref().filter(|live| {
            live.recorder.stalled() && !self.row_here(live.session, live.recorder.path())
        })
    }

    pub fn notices_elsewhere(&self) -> impl Iterator<Item = &Notice> {
        self.notices.iter().filter(|notice| {
            notice.clip.needs_dm() && (notice.clip == Clip::Check || !notice.on_row(self))
        })
    }

    pub fn dismiss_start(&mut self, session: Uuid) {
        self.notices
            .retain(|notice| notice.session != session || notice.recording.is_some());
    }

    pub fn dismiss_notice(&mut self, recording: &Path) {
        if let Some(at) = self
            .notices
            .iter()
            .position(|notice| notice.recording.as_deref() == Some(recording))
        {
            let removed = self.notices.remove(at);
            if removed.pending_status.is_some() && self.selected == Some(removed.session) {
                self.refresh_recordings();
            }
        }
    }

    fn raise(
        &mut self,
        clip: Clip,
        session: Uuid,
        subject: String,
        words: String,
        recording: &Path,
        pending_status: Option<String>,
    ) {
        self.dismiss_notice(recording);
        if !clip.needs_dm() {
            self.acts.say(recording.display(), words.clone());
            self.acts.owned_by(session);
        }
        if clip != Clip::New {
            self.notices.push(Notice {
                clip,
                words,
                session,
                subject,
                recording: Some(recording.to_owned()),
                missing_checks: None,
                pending_status,
            });
        }
    }

    /// The notice for the rail: first what needs the DM.
    pub fn rail_notice(&self) -> Option<&Notice> {
        if self.recording() || self.processing() {
            return None;
        }
        let mut last = self.notices.iter().rev();
        last.find(|notice| notice.clip.needs_dm())
            .or(self.notices.last())
    }

    pub fn recovers(&self, path: &Path) -> bool {
        match &self.live {
            Some(live) => live.recorder.stalled() && live.recorder.path() == path,
            None => (self.notices.iter()).any(|notice| {
                notice.clip == Clip::Stopped && notice.recording.as_deref() == Some(path)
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

    pub fn processing_close_advice(&self) -> Option<&'static str> {
        self.job.as_ref().map(|(job, _)| job.close_advice())
    }

    pub fn job_of(&self, path: &Path) -> Option<&Job> {
        let job = self.job.as_ref().map(|(job, _)| job);
        job.filter(|job| job.recording == path)
    }

    pub fn live_clip(&self) -> Option<Clip> {
        let recorder = &self.live.as_ref()?.recorder;
        Some(match recorder.health() {
            _ if recorder.restarting() => Clip::Restarting,
            _ if recorder.finishing() => Clip::Stopping,
            Health::Stalled | Health::Stopped(_) => Clip::NotSaving,
            Health::Silent => Clip::Silent,
            Health::Starting | Health::Hearing => Clip::Recording,
        })
    }

    /// The recording for the rail, with its time or its step.
    pub fn clip_line(&self) -> Option<(Clip, String)> {
        if let Some(live) = &self.live {
            let (clip, time) = (self.live_clip()?, clock(live.recorder.seconds()));
            Some((clip, format!("{} {time}", clip.status().word)))
        } else if let Some((job, _)) = &self.job {
            let words = format!("Processing · {}", job.progress.words());
            Some((Clip::Processing, words))
        } else {
            let clip = self.rail_notice()?.clip;
            Some((clip, clip.status().word.to_owned()))
        }
    }

    pub fn run_notice(&self) -> Option<&'static str> {
        (self.live_clip() == Some(Clip::Silent)).then_some(SILENCE_ADVICE)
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
            Health::Silent => SILENCE_ADVICE,
            Health::Hearing if recorder.heard_just_now() => "Hearing sound",
            Health::Hearing => "Quiet",
        })
    }

    pub fn recording_file_gone(&self) -> bool {
        let live = self.live.as_ref();
        self.folder_missing() || live.is_some_and(|live| !live.recorder.path().is_file())
    }

    pub fn open_live_recording(&mut self) {
        let target = if let Some(live) = &self.live {
            Some((live.session, Some(live.recorder.path().to_owned())))
        } else if let Some((job, session)) = &self.job {
            Some((*session, Some(job.recording.clone())))
        } else {
            self.rail_notice()
                .map(|notice| (notice.session, notice.recording.clone()))
        };
        if let Some((session, path)) = target {
            self.open_recording(session, path);
        }
    }

    pub fn open_recording(&mut self, session: Uuid, path: impl Into<Option<PathBuf>>) {
        self.asks.push(Ask::SessionsPage);
        let already_open = self.selected == Some(session);
        self.open(session);
        if self.selected == Some(session) {
            self.reading = None;
            self.gv_choose_panel(Panel::Recordings);
            self.reveal_recording = path.into();
            if already_open {
                self.refresh_recordings();
            } else {
                // Selecting a different session just read its recordings.
                self.check_recording_target();
            }
        }
    }

    fn check_recording_target(&mut self) {
        let Some(target) = self.reveal_recording.as_ref() else {
            return;
        };
        let Some(notice) = self.notices.iter_mut().find(|notice| {
            Some(notice.session) == self.selected && notice.recording.as_ref() == Some(target)
        }) else {
            return;
        };
        let Some(checks) = &mut notice.missing_checks else {
            // Only a requested check of this WAV can retire its warning. The list
            // has a duration only when the WAV header and data could be read.
            if notice.clip == Clip::Check
                && self
                    .recordings
                    .iter()
                    .any(|row| row.path == *target && row.seconds.is_some())
            {
                let path = target.clone();
                self.dismiss_notice(&path);
            }
            return;
        };
        *checks += 1;
        // A problem stays in the banner with its original reason and a way to check again.
        if let Some(path) = self.reveal_recording.take()
            && !notice.clip.needs_dm()
        {
            self.forget_notices_of(&path);
            self.acts.refuse(format!(
                "Splat could not find {}. Check whether the recording moved or was deleted.",
                path.display()
            ));
        }
    }

    pub fn record_blocked(&self, settings: &ProcessingSettings) -> Option<String> {
        self.record_status(settings).0
    }

    /// Why Record waits, and whether to offer recording settings.
    pub fn record_status(&self, settings: &ProcessingSettings) -> (Option<String>, bool) {
        if let Some(why) = self.selected.and_then(|id| self.session_use_blocked(id)) {
            return (Some(why.to_owned()), false);
        }
        if let Some(warning) = self.folder_read_warning() {
            return (Some(format!("{warning}. Check the Session page.")), false);
        }
        if self.gv_none_yet() && !self.folder_missing() {
            return (
                Some("Make a session first. Then choose Record on the Session page.".into()),
                false,
            );
        }
        let blocked = self.recorder_blocked(settings);
        let link = blocked.is_some();
        (blocked, link)
    }

    fn recorder_blocked(&self, settings: &ProcessingSettings) -> Option<String> {
        if self.folder.as_ref().is_none_or(|folder| !folder.is_dir()) {
            Some(NO_FOLDER.to_owned())
        } else if let Some(live) = &self.live {
            Some(format!("Stop the recording of {} first.", live.label))
        } else {
            settings.ready_recorder().err().map(str::to_owned)
        }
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
        let label = self.distinct_name(request.session)?;
        let other = match request.switch_from {
            Some(id) => {
                let active = self.distinct_name(id).map(|name| format!("“{name}”"));
                let active = active.as_deref().unwrap_or("the missing session");
                match request.fight {
                    Some(_) => format!(
                        "The fight is in {active}. Record that session or pause the fight before switching to “{label}”."
                    ),
                    None => format!(
                        "You are playing {active}. Switching to “{label}” moves play and new notes there."
                    ),
                }
            }
            None => match dated {
                Some(date) => format!("Record “{label}” again? Its date is {date}."),
                None => format!("Record “{label}”."),
            },
        };
        Some(consent(&other, settings))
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
        // The DM can also choose the active session. Check that choice at start.
        let blocked = self.recorder_blocked(settings);
        let result = blocked.map_or_else(|| self.start_recording(settings, session), Err);
        if let Err(error) = result {
            self.acts.refuse(error);
        }
    }

    pub fn record_again(&mut self, settings: &ProcessingSettings, ctx: &StateContext) {
        let Some(live) = &self.live else {
            return;
        };
        let session = live.session;
        let ready = if !live.recorder.stalled() {
            Err("Stop recording first.")
        } else if self.recording_file_gone() {
            Err("Stop recording and check the session folder.")
        } else {
            settings.ready_recorder().map(drop)
        };
        if let Err(why) = ready {
            return self.acts.refuse(why);
        }
        let label = live.label.clone();
        self.stop_recording(ctx);
        if let Err(error) = self.start_recording(settings, session) {
            self.restart_failed(session, &label, &error);
        }
    }

    fn restart_failed(&mut self, session: Uuid, label: &str, error: &str) {
        self.dismiss_start(session);
        self.notices.push(Notice {
            clip: Clip::StartFailed,
            words: format!("The recording of “{label}” did not start again. {error}"),
            subject: format!("“{label}”"),
            session,
            recording: None,
            pending_status: None,
            missing_checks: None,
        });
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
        let title = if path == live.recorder.path() {
            recording_title(live.recorder.destination())
        } else {
            recording_title(&path)
        };
        let subject = format!("“{label}” · {title}");
        use crate::recording::{Empty, Layout};
        let empty = Empty::check(&path).is_some_and(Empty::remove);
        let held = Layout::read(&path).map(|layout| layout.data_length > 0);
        let held = held.ok().or(empty.then_some(false));
        let mut pending_status = None;
        let (clip, words) = match (held, live.recorder.health()) {
            (None, _) => {
                let words = format!(
                    "Splat could not verify the recording of {subject}. Please check the Recordings folder for moved or hidden WAV files. Look for {}.",
                    path.display()
                );
                (Clip::Check, words)
            }
            (Some(held), Health::Stopped(said)) => {
                let reason = stop_reason(said);
                let state = Owned::RecordingState { recording: &path };
                let status = format!("Stopped by itself: Reason: {reason}.");
                owned::write(state, status.as_bytes()).ok();
                pending_status = Some(status);
                let kept = match held {
                    true => "What it captured is kept.",
                    false => "Nothing was captured.",
                };
                let next = match reason.as_str() {
                    _ if self.folder_missing() => "Check the session folder, then record again.",
                    NO_MICROPHONE => "Choose an input, then record again.",
                    _ => "Check the microphone, then record again.",
                };
                let words = format!(
                    "The recording of {subject} stopped by itself: {reason}. {kept} {next}"
                );
                (Clip::Stopped, words)
            }
            (Some(true), _) => {
                let words = format!("Recording saved: {}.", recording_title(&path));
                (Clip::Saved, words)
            }
            (Some(false), _) => (Clip::New, format!("Nothing was recorded for “{label}”.")),
        };
        self.raise(clip, session, subject, words, &path, pending_status);
        self.refresh_recordings();
        if let Some(restart) = finished.restart
            && let Err(error) =
                self.begin_recording(session, restart.tool, restart.input.as_deref())
        {
            self.restart_failed(session, &label, &error);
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
        // A recording starts the play of its session. A sync can change the folder at any time.
        if self.explicit_play() != Some(session) {
            self.refresh();
            if let Some(reason) = self.note_blocked(session) {
                return Err(reason);
            }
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
        // A restart can arrive after the original press.
        if let Some(why) = self.session_use_blocked(session) {
            return Err(why.to_owned());
        }
        let folder = self.folder.as_ref().filter(|folder| folder.is_dir());
        let path = new_recording_path(folder.ok_or(NO_FOLDER)?, session);
        if let Some(campaign) = self.file_owner() {
            campaign.check_note(&path)?;
        }
        let label = self.recording_session_label(session);
        let recorder = Recorder::start(tool, input, path)?;
        self.play_for_activity(session, label.clone());
        if let Some(start) = &mut self.undo_play {
            start.recorded = true;
        }
        self.notices.retain(|notice| {
            let recorder = matches!(notice.clip, Clip::Saved | Clip::Stopped | Clip::StartFailed);
            notice.session != session || !recorder
        });
        self.live = Some(Live {
            session,
            label,
            recorder,
        });
        self.refresh_recordings();
        Ok(())
    }

    fn recording_session_label(&self, session: Uuid) -> String {
        self.distinct_name(session)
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
        self.processing_plan(recording, settings).err()
    }

    pub fn processing_plan(
        &self,
        recording: &Recording,
        settings: &ProcessingSettings,
    ) -> Result<ProcessingPlan, ProcessBlock> {
        if let Some(job) = self.job_of(&recording.path) {
            return Err((job.progress.words(), None));
        }
        let words = if recording.bytes.is_none() {
            "Audio removed. Restore the WAV file to process it."
        } else if self.recorder_may_write(&recording.path) {
            "Stop recording first."
        } else if self.job.is_some() {
            "One recording is processed at a time."
        } else {
            let plan = recording.plan.as_ref().map_err(|why| (why.clone(), None))?;
            if let Some(link) = settings.problem(plan.audio) {
                return Err((link.words.clone(), Some(link)));
            }
            return Ok(*plan);
        };
        Err((words.to_owned(), None))
    }

    pub fn processing_context(&mut self, book: &Book) -> Option<(String, String)> {
        let session = self.selected?;
        let Some(draft) = &self.draft else {
            let why = "Splat cannot open the session note. Check the session folder and try again.";
            self.acts.refuse(why);
            return None;
        };
        let file = || crate::sessions::path_name(&draft.path);
        // Keep the folder path out of the speech hint and the processing context.
        let label = self
            .gv_selected_note()
            .map(Note::label)
            .unwrap_or_else(file);
        let events = recorded_events(book, session);
        let context = recording_context(&label, draft.body.as_str(), &events);
        Some((label, context))
    }

    pub fn replacement(&self, row: &Recording) -> Option<&Replace> {
        let (plan, question) = self.confirm_again.as_ref()?;
        (question.recording() == row.path && row.plan.as_ref().ok() == Some(plan))
            .then_some(question)
    }

    pub fn keep_results(&mut self) {
        self.confirm_again = None;
    }

    pub fn replace_question(&self, replace: &Replace, settings: &ProcessingSettings) -> String {
        let title = recording_title(replace.recording());
        let gone = if replace.to_trash() {
            "A review or warning that the new result does not have goes to the Trash."
        } else {
            "This disk has no Trash, so a review or warning that the new result does not have is deleted for good. You cannot undo this."
        };
        format!(
            "{} It replaces the summary, first pass, checked transcript and review for {title}. {gone} Added events stay on the Timeline.",
            replacement_destination(settings)
        )
    }

    /// Only the confirmation can spend the approval held by this row.
    pub fn process_recording(
        &mut self,
        ctx: &StateContext,
        shown: &Recording,
        confirm: bool,
        settings: &ProcessingSettings,
        book: &Book,
    ) {
        let Some(session) = self.selected else {
            return;
        };
        if let Err(why) = self.check_owners([shown.path.as_path()]) {
            return self.acts.refuse(why);
        }
        let recording = Recording::read(&shown.path, session);
        if recording.plan != shown.plan {
            self.refresh_recordings();
            return self.acts.refuse(
                "The recording files changed. Nothing was sent. Check what processing will send.",
            );
        }
        let plan = match self.processing_plan(&recording, settings) {
            Ok(plan) => plan,
            Err((why, _)) => return self.acts.refuse(why),
        };
        let replace = if confirm {
            if self.replacement(&recording).is_none() {
                return;
            }
            self.confirm_again.take().map(|(_, question)| question)
        } else if plan.replacing() {
            self.confirm_again = Some((plan, Replace::of(&recording.path)));
            return;
        } else {
            self.confirm_again = None;
            None
        };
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
                campaign: self.file_owner(),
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
            plan,
            settings.key_loader(plan.audio),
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
        self.acts.changed(path.display());
        self.dismiss_notice(path);
    }

    pub(super) fn finish_job(&mut self, result: Result<Option<String>, String>) {
        let Some((job, session)) = self.job.take() else {
            return;
        };
        let path = job.recording.clone();
        let label = self.recording_session_label(session);
        let title = recording_title(&path);
        let subject = format!("“{label}” · {title}");
        let step = format!("It stopped at “{}”.", job.progress.words());
        let (clip, status, words) = match result {
            Ok(Some(_)) => (
                Clip::Warned,
                None,
                format!("Check the warning for {subject} before you use the result."),
            ),
            Ok(None) => {
                let next = "Read the result, and add the events you want to the Timeline.";
                (
                    Clip::Processed,
                    None,
                    format!("{subject} is processed. {next}"),
                )
            }
            Err(error) if error == processing::CANCELLED => {
                let advice = job.cancellation_advice();
                let status = Some(format!("{CANCELLED}: {step} {advice}"));
                let words = format!("{CANCELLED} for {subject}. {advice}");
                (Clip::Cancelled, status, words)
            }
            Err(error) => {
                let error = job.failure_advice(error);
                let words = format!(
                    "Processing “{label}” failed. Splat kept the completed work for {title}. {error}"
                );
                let status = Some(format!("{FAILED}: {step} {error}"));
                (Clip::Failed, status, words)
            }
        };
        if job
            .campaign
            .as_ref()
            .is_none_or(|campaign| campaign.check_note(&path).is_ok())
        {
            let state = Owned::RecordingState { recording: &path };
            match &status {
                Some(status) => owned::write(state, status.as_bytes()).ok(),
                None => owned::remove(state).ok(),
            };
        }
        self.raise(clip, session, subject, words, &path, status);
        if self.selected == Some(session) {
            self.refresh_recordings();
            // Even a failed or cancelled job can have written some files.
            self.refresh_reading(&path);
        }
    }

    pub fn add_marked(&mut self, path: &Path, suggestion: &Suggestion, book: &mut Book) {
        if suggestion.text(path).is_none() {
            self.recording_changed();
        } else if book.add_blocked().is_none()
            && let name = self.added_to_name(Some(suggestion.source.session))
            && book.add_marker(&suggestion.source, name.as_deref())
        {
            self.event_act = book.acts.newest_first().next().map(|act| act.id);
            book.save();
        }
    }

    fn recording_changed(&mut self) {
        self.refresh_recordings();
        let why = "The recording changed. Read its events again.";
        self.acts.refuse(why);
    }

    pub fn read_marked(&mut self, path: &Path, suggestion: &Suggestion) {
        let Some(text) = suggestion.text(path) else {
            return self.recording_changed();
        };
        let mut reading = Self::reading_of(path, suggestion.made, Ok(text));
        if let Some((words, _)) = reading.markers.get(suggestion.nth) {
            reading.show_byte(words.start);
        }
        self.reading = Some(reading);
    }

    pub fn read_made(&mut self, path: &Path, made: Made) {
        let left = self.reading.take().filter(|left| left.recording == path);
        let mut reading = Self::load_reading(path, made);
        if let Some(left) = left {
            reading.places = left.places;
            let last = left.place();
            reading.places[left.made as usize] = Some(last);
            let kept = reading.places[made as usize];
            if let Some(place) = kept
                && let Some((at, _)) = reading.parts.get(place.part)
                && part_seconds(at) == place.time
            {
                reading.show(place.part, ReadingScroll::Keep);
            } else {
                reading.near(kept.unwrap_or(last).time);
            }
        }
        self.reading = Some(reading);
    }

    fn load_reading(path: &Path, made: Made) -> Reading {
        let file = made.path(path);
        let text = fs::read_to_string(&file).map_err(splat_content::file_fault::on_read(&file));
        Self::reading_of(path, made, text)
    }

    /// Keep Find and the exact scroll for unchanged words. A replaced file starts near the
    /// same time, with no match or marker left over from the previous text.
    fn refresh_reading(&mut self, path: &Path) {
        let Some(old) = self.reading.as_mut().filter(|old| old.recording == path) else {
            return;
        };
        if !self
            .recordings
            .iter()
            .any(|row| row.path == path && row.has(old.made))
        {
            self.reading = None;
            self.reveal_recording = Some(path.to_owned());
            return;
        }
        let mut new = Self::load_reading(path, old.made);
        if old.full_text == new.full_text
            && old.markers == new.markers
            && old.error == new.error
            && old.summary == new.summary
        {
            old.short_of = new.short_of;
        } else {
            new.places = old.places;
            if old.made == Made::Transcript
                && old.error.is_none()
                && new.full_text.starts_with(old.full_text.as_ref())
                && old.part < new.parts.len()
            {
                // The selected part still owns its scroll. Find indexes the longer text.
                new.show(old.part, ReadingScroll::Appended);
            } else {
                new.near(old.place().time);
            }
            *old = new;
        }
    }

    fn reading_of(path: &Path, made: Made, text: Result<String, String>) -> Reading {
        let (text, mut error) = match text {
            Ok(text) => (text, None),
            Err(error) => (String::new(), Some(error)),
        };
        // The reader supplies its own warning. Find, parts and marker offsets all
        // use the same text. Keep the original preface for Add to notes.
        let source = splat_content::normalise_line_endings(body_of(&text));
        let visible = match made {
            Made::Summary => source
                .trim_start_matches('\n')
                .strip_prefix(processing::SUMMARY_WARNING)
                .unwrap_or(&source),
            _ => &source,
        };
        let preface = &source[..source.len() - visible.len()];
        let (body, markers) = timeline::markers_for_reading(visible);
        if error.is_none() && body.trim().is_empty() {
            error = Some(format!("{} has no text.", made.path(path).display()));
        }
        let short_of = if made == Made::Transcript && error.is_none() {
            processing::transcript_short_of(path, &text).unwrap_or_else(|why| {
                error = Some(why);
                None
            })
        } else {
            None
        };
        let mut reading = Reading {
            recording: path.to_owned(),
            title: recording_title(path),
            made,
            summary: (made == Made::Summary && error.is_none())
                .then(|| crate::sessions::nested_in_note(format!("{preface}{body}").trim())),
            error,
            short_of,
            parts: parts_of(&body),
            full_text: body.into(),
            part: 0,
            body: "".into(),
            passage: None,
            opening: None,
            markers,
            marked: None,
            places: Default::default(),
        };
        reading.show(0, ReadingScroll::Reset);
        reading
    }

    pub fn read_part(&mut self, part: usize) {
        if let Some(reading) = &mut self.reading
            && part < reading.parts.len()
        {
            reading.show(part, ReadingScroll::Reset);
        }
    }

    pub fn read_match(&mut self, byte: usize) {
        if let Some(reading) = &mut self.reading {
            reading.show_byte(byte);
        }
    }

    pub fn summary_to_notes(&mut self, shown: &Arc<str>) {
        let Some(reading) = self
            .reading
            .as_ref()
            .filter(|reading| reading.summary.is_some() && Arc::ptr_eq(&reading.full_text, shown))
        else {
            return;
        };
        let path = reading.recording.clone();
        if self.job_of(&path).is_some() {
            return;
        }
        self.refresh_reading(&path);
        let current = self
            .reading
            .as_ref()
            .filter(|reading| Arc::ptr_eq(&reading.full_text, shown));
        let Some(summary) = current.and_then(|reading| reading.summary.clone()) else {
            let name = crate::sessions::path_name(&Made::Summary.path(&path));
            return self.acts.refuse(format!(
                "{name} changed. Check the summary before adding it."
            ));
        };
        self.add_to_note(&summary, "Recording summary".to_owned());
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
            return self.acts.refuse(reason);
        }
        if let Err(why) = self.check_owners([shown.path.as_path()]) {
            return self.acts.refuse(why);
        }
        self.reading = None;
        let told = crate::sessions::delete_recording(&shown);
        if !shown.path.exists() {
            self.forget_notices_of(&shown.path);
        }
        match told {
            Err(why) => self.acts.refuse(why),
            Ok(words) => {
                self.acts.say(shown.path.display(), words);
                self.acts.owned_by(self.page_shown());
            }
        }
        self.refresh_recordings();
    }
}
