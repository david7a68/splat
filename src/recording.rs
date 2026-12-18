//! Audio capture for a session. The host's own recorder does the capture, as a child
//! process: `pw-record`, then `parecord`, then `arecord`. It writes 16 kHz mono PCM, which
//! is small enough for a long session and what speech services expect. The app reads the
//! growing file to confirm that sound arrives, and the child stops if the app dies.
//!
//! Test builds never start a process or touch a microphone (see `Recorder::start`).
use std::{
    fs,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

pub const SAMPLE_RATE: u32 = 16_000;
const BYTES_PER_SECOND: u64 = SAMPLE_RATE as u64 * 2;
/// A 16-bit peak below this is quiet room noise or a muted input.
const SILENCE_PEAK: i32 = 180;
const CHECK_EVERY: Duration = Duration::from_secs(1);
/// A recorder buffers, so a file can pause briefly without anything being wrong.
const STALLED_AFTER: Duration = Duration::from_secs(10);
const STOP_WAIT: Duration = Duration::from_secs(5);
/// A table goes quiet often. Only this long a silence means the input can be wrong.
const SILENT_AFTER: Duration = Duration::from_secs(60);
const HEARD_FOR: Duration = Duration::from_secs(5);
/// How far back from a part's limit to look for a quiet place to cut.
const CUT_SEARCH_SECONDS: u64 = 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    PwRecord,
    Parecord,
    Arecord,
    /// Test builds only: a fixed file, and no process.
    #[cfg(any(test, feature = "test-support"))]
    Simulated,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Self::PwRecord => "pw-record",
            Self::Parecord => "parecord",
            Self::Arecord => "arecord",
            #[cfg(any(test, feature = "test-support"))]
            Self::Simulated => "test recorder",
        }
    }

    /// Only `arecord` cannot use a source name from `pactl`.
    pub fn can_choose_input(self) -> bool {
        self != Self::Arecord
    }

    fn command(self, input: Option<&str>, path: &Path) -> Command {
        self.capture_command(input, Some(path))
    }

    /// A file gets WAV headers. The level check reads raw PCM from stdout only.
    fn capture_command(self, input: Option<&str>, path: Option<&Path>) -> Command {
        let mut command = match self {
            Self::PwRecord => {
                let mut command = Command::new("pw-record");
                command.args(["--rate", "16000", "--channels", "1", "--format", "s16"]);
                if let Some(input) = input {
                    // Without this, a missing input falls back to another microphone.
                    command.arg("--target").arg(input);
                    command.args(["--properties", "{ node.dont-fallback = true }"]);
                }
                command
            }
            Self::Parecord => {
                let mut command = Command::new("parecord");
                command.args([
                    "--rate=16000",
                    "--channels=1",
                    "--format=s16le",
                    if path.is_some() {
                        "--file-format=wav"
                    } else {
                        "--raw"
                    },
                ]);
                if let Some(input) = input {
                    command.arg(format!("--device={input}"));
                }
                command
            }
            Self::Arecord => {
                let mut command = Command::new("arecord");
                command.args([
                    "-q",
                    "-f",
                    "S16_LE",
                    "-r",
                    "16000",
                    "-c",
                    "1",
                    "-t",
                    if path.is_some() { "wav" } else { "raw" },
                ]);
                command
            }
            #[cfg(any(test, feature = "test-support"))]
            Self::Simulated => unreachable!("the simulated recorder starts no process"),
        };
        if let Some(path) = path {
            command.arg(path);
        } else if self == Self::PwRecord {
            // Otherwise stdout starts with an AU header, which sounds loud even in silence.
            command.args(["--raw", "-"]);
        }
        command
    }

    /// Read up to two seconds of sound on a worker. Even a device which opens
    /// but never supplies samples must stop. Never write a recording or open a session.
    #[cfg(not(any(test, feature = "test-support")))]
    pub fn check_input(self, input: Option<&str>) -> Option<bool> {
        let mut command = self.capture_command(input, None);
        stop_with_parent(&mut command);
        let mut child = command
            .env_remove("LD_LIBRARY_PATH")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .ok()?;
        let (send, receive) = mpsc::channel();
        if let Some(mut stream) = child.stdout.take() {
            std::thread::spawn(move || {
                let mut samples = vec![0; BYTES_PER_SECOND as usize * 2];
                if stream.read_exact(&mut samples).is_ok() {
                    let _ =
                        send.send(amplitudes(&samples).any(|peak| i32::from(peak) >= SILENCE_PEAK));
                }
            });
        }
        let result = receive.recv_timeout(Duration::from_secs(3)).ok();
        let _ = child.kill();
        let _ = child.wait();
        result
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn check_input(self, input: Option<&str>) -> Option<bool> {
        (self == Self::Simulated).then_some(input == Some("table.mic"))
    }
}

#[cfg(not(any(test, feature = "test-support")))]
fn host_command(program: &str) -> Command {
    let mut command = Command::new(program);
    // The development shell points this at Nix libraries, which host tools must not load.
    command.env_remove("LD_LIBRARY_PATH");
    command
}

pub fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|folder| folder.join(program).is_file())
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    pub name: String,
    pub description: String,
}

/// `pactl list sources`, without anything that only captures what the computer plays.
#[cfg(any(test, not(feature = "test-support")))]
fn parse_sources(text: &str) -> Vec<Input> {
    let mut inputs: Vec<Input> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix("Name: ") {
            inputs.push(Input {
                name: name.to_owned(),
                description: name.to_owned(),
            });
        } else if let Some(description) = line.strip_prefix("Description: ")
            && let Some(input) = inputs.last_mut()
        {
            description.clone_into(&mut input.description);
        }
    }
    inputs.retain(|input| !input.name.ends_with(".monitor"));
    inputs
}

/// What this computer can record with. It can block, so it runs on its own thread.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Probe {
    pub tool: Option<Tool>,
    pub inputs: Vec<Input>,
}

impl Probe {
    /// Keep the device key intact. Show the distinguishing part first, even in a narrow menu.
    pub(crate) fn label_inputs(&mut self) {
        let mut groups = std::collections::BTreeMap::<_, Vec<_>>::new();
        for input in &mut self.inputs {
            groups
                .entry(input.description.clone())
                .or_default()
                .push(input);
        }
        for group in groups.values_mut().filter(|group| group.len() > 1) {
            group.sort_by(|a, b| a.name.cmp(&b.name));
            let first = &group[0].name;
            let last = &group[group.len() - 1].name;
            let start = first
                .bytes()
                .zip(last.bytes())
                .take_while(|(a, b)| a == b)
                .enumerate()
                .filter_map(|(i, (c, _))| matches!(c, b'.' | b'-' | b'_').then_some(i + 1))
                .last()
                .unwrap_or(0);
            for input in group {
                input.description = format!("{} · {}", &input.name[start..], input.description);
            }
        }
    }
}

#[cfg(not(any(test, feature = "test-support")))]
pub fn probe() -> mpsc::Receiver<Probe> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let tool = [
            (Tool::PwRecord, "pw-record"),
            (Tool::Parecord, "parecord"),
            (Tool::Arecord, "arecord"),
        ]
        .into_iter()
        .find_map(|(tool, program)| on_path(program).then_some(tool));
        let inputs = host_command("pactl")
            .env("LC_ALL", "C")
            .args(["list", "sources"])
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| parse_sources(&String::from_utf8_lossy(&output.stdout)))
            .unwrap_or_default();
        let _ = tx.send(Probe { tool, inputs });
    });
    rx
}

#[cfg(any(test, feature = "test-support"))]
pub fn probe() -> mpsc::Receiver<Probe> {
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(Probe {
        tool: Some(Tool::Simulated),
        inputs: vec![
            Input {
                name: "table.mic".into(),
                description: "Table microphone".into(),
            },
            Input {
                name: "desk.mic".into(),
                description: "Desk microphone".into(),
            },
        ],
    });
    rx
}

/// How the recording looks right now. Each state has words where the DM looks.
#[derive(Clone, Debug, PartialEq)]
pub enum Health {
    /// Just started. Nothing says yet whether sound arrives.
    Starting,
    /// Sound in the last second.
    Hearing,
    /// The file grows, but it has held only silence for a while. The input can be muted.
    Silent,
    /// The file has not grown for some seconds.
    Stalled,
    /// The recorder stopped by itself, with its own words if it gave any.
    Stopped(String),
}

enum Capture {
    Child {
        child: Child,
        errors: fs::File,
    },
    /// The worker owns the child until it finishes writing.
    Finishing {
        worker: std::thread::JoinHandle<()>,
        restart: Option<Restart>,
    },
    /// The WAV has left the recorder.
    Done,
    #[cfg(any(test, feature = "test-support"))]
    Simulated,
    #[cfg(test)]
    Delayed(mpsc::Receiver<()>),
}

/// Keep the .wav suffix for the host tools and the recording list. After a crash the
/// recording is still on that list. Only this private file ever reaches a recorder or
/// the header repair. Its final name is a request, never a reservation.
struct RecordingFile {
    base: PathBuf,
    private: tempfile::TempPath,
    destination: PathBuf,
}

/// A result without audio still owns its recording name, both in the list and on disk.
pub(crate) const EXTENSIONS: &[&str] = &[
    ".wav",
    ".transcript.md",
    ".summary.md",
    ".marked.md",
    ".cleaned.md",
    ".review.md",
    ".warning.md",
    ".state.txt",
];

fn vacant_names(base: &Path) -> impl Iterator<Item = io::Result<PathBuf>> {
    let stem = base.file_stem().unwrap_or_default().to_string_lossy();
    (1..=u64::MAX).filter_map(move |n| {
        let name = if n == 1 {
            stem.to_string()
        } else {
            format!("{stem} ({n})")
        };
        for suffix in EXTENSIONS {
            match base.with_file_name(format!("{name}{suffix}")).try_exists() {
                Ok(true) => return None,
                Ok(false) => (),
                Err(error) => return Some(Err(error)),
            }
        }
        Some(Ok(base.with_file_name(format!("{name}.wav"))))
    })
}

impl RecordingFile {
    fn new(base: PathBuf) -> Result<Self, String> {
        let parent = base.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(splat_content::file_fault::on_make_folder(parent))?;
        let private = tempfile::Builder::new()
            .prefix(".splat-recording-")
            .suffix(".wav")
            .tempfile_in(parent)
            .map_err(splat_content::file_fault::on_write(&base))?
            .into_temp_path();
        let destination = vacant_names(&base)
            .next()
            .transpose()
            .map_err(splat_content::file_fault::on_write(&base))?
            .ok_or("No free recording name.")?;
        Ok(Self {
            base,
            private,
            destination,
        })
    }

    /// The child has closed its file. If a sync took the name, try the next numbered
    /// name. On any other failure the private WAV itself stays in the recording list.
    fn publish(&self) -> PathBuf {
        let _ = repair_header(&self.private);
        for path in vacant_names(&self.base).map_while(Result::ok) {
            match splat_campaign::file_batch::move_new(&self.private, &path) {
                Ok(()) => return path,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => break,
            }
        }
        self.private.to_path_buf()
    }
}

/// The input chosen when Record again was pressed. Only a retiring recorder can
/// have a restart, and it returns it once, with its finished file.
pub(crate) struct Restart {
    pub tool: Tool,
    pub input: Option<String>,
}

pub(crate) struct Finished {
    pub path: PathBuf,
    pub restart: Option<Restart>,
}

pub struct Recorder {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) simulated_input: Option<String>,
    capture: Capture,
    file: RecordingFile,
    health: Health,
    size: u64,
    grew: Instant,
    heard: Instant,
    /// When sound was last heard, on the frame clock (`crate::frame_clock`): `Hearing sound`
    /// ends `HEARD_FOR` later by the frame clock, in the owner update (`expire`). `heard` stays
    /// the wall clock for silence.
    heard_at: f64,
    /// `Hearing sound` stands: set when sound is heard, ended by `expire`.
    hearing: bool,
    checked: Instant,
}

/// Ask the child to finish its file if this process dies. It must not go on listening.
fn stop_with_parent(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: prctl is async-signal-safe, and nothing else runs between fork and exec.
    unsafe {
        command.pre_exec(|| {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGINT) == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        });
    }
}

/// Why a recorder did not start: the call that failed, set where it failed, so the words name
/// the file or the program that the system refused.
#[derive(Debug)]
enum StartFault {
    /// The temporary file that keeps the recorder's own messages.
    Log(std::io::Error),
    /// The recorder program itself.
    Program(std::io::Error),
}

impl Recorder {
    /// Start a private capture beside the proposed path.
    pub fn start(tool: Tool, input: Option<&str>, path: PathBuf) -> Result<Self, String> {
        let file = RecordingFile::new(path)?;
        #[cfg(any(test, feature = "test-support"))]
        if tool == Tool::Simulated {
            splat_campaign::file_batch::outside::write(
                &file.private,
                wav_bytes(&vec![1000_i16; SAMPLE_RATE as usize]),
            )
            .map_err(splat_content::file_fault::on_write(&file.destination))?;
            let mut recorder = Self::with(Capture::Simulated, file);
            recorder.simulated_input = input.map(str::to_owned);
            return Ok(recorder);
        }
        let command = tool.command(input, &file.private);
        Self::spawn(command, file).map_err(|fault| match fault {
            StartFault::Log(error) => {
                splat_content::file_fault::FileFault::write("the recorder’s temporary log", &error)
                    .message()
            }
            StartFault::Program(error) => splat_content::file_fault::program_fault(
                &format!("{} did not start", tool.name()),
                &error,
            ),
        })
    }

    fn spawn(mut command: Command, file: RecordingFile) -> Result<Self, StartFault> {
        command.env_remove("LD_LIBRARY_PATH");
        stop_with_parent(&mut command);
        let errors = tempfile::tempfile().map_err(StartFault::Log)?;
        let log = errors.try_clone().map_err(StartFault::Log)?;
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .map_err(StartFault::Program)?;
        Ok(Self::with(Capture::Child { child, errors }, file))
    }

    fn with(capture: Capture, mut file: RecordingFile) -> Self {
        // A failed start leaves no file. Once capture starts, a failed publication must
        // never delete audio or a file that appeared at the old name after the move.
        file.private.disable_cleanup(true);
        let now = Instant::now();
        Self {
            #[cfg(any(test, feature = "test-support"))]
            simulated_input: None,
            capture,
            file,
            health: Health::Starting,
            size: 0,
            grew: now,
            heard: now,
            heard_at: crate::frame_clock::now(),
            hearing: true,
            checked: now,
        }
    }

    pub fn path(&self) -> &Path {
        &self.file.private
    }

    pub(crate) fn destination(&self) -> &Path {
        &self.file.destination
    }

    /// How much audio is in the file. It stops when the audio stops being saved, so that
    /// a clock on screen cannot look healthy during a stall.
    pub fn seconds(&self) -> u64 {
        self.size.saturating_sub(WAV_HEADER as u64) / BYTES_PER_SECOND
    }

    /// Sound in the last few seconds, as of the last owner update (`expire`). It reads no clock.
    pub fn heard_just_now(&self) -> bool {
        self.hearing
    }

    /// The owner update of `Hearing sound`, on every frame, outside `poll`'s wall-clock pause:
    /// it ends `HEARD_FOR` after the last sound on the frame clock. While it stands, the frame
    /// clock's time left, for a repaint at its end.
    pub fn expire(&mut self) -> Option<std::time::Duration> {
        if !self.hearing {
            return None;
        }
        if crate::frame_clock::passed(self.heard_at, HEARD_FOR) {
            self.hearing = false;
            return None;
        }
        let left = HEARD_FOR.as_secs_f64() - (crate::frame_clock::now() - self.heard_at);
        Some(std::time::Duration::from_secs_f64(left.max(0.0)))
    }

    pub fn health(&self) -> &Health {
        &self.health
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_health(&mut self, health: Health) {
        self.heard = Instant::now();
        self.heard_at = crate::frame_clock::now();
        self.hearing = true;
        self.health = health;
    }

    /// Look at the child and the file, about once a second.
    pub fn poll(&mut self) {
        let now = Instant::now();
        if now.duration_since(self.checked) < CHECK_EVERY {
            return;
        }
        self.checked = now;
        let Capture::Child { child, errors } = &mut self.capture else {
            return;
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut words = String::new();
                let _ = errors.seek(SeekFrom::Start(0));
                let _ = errors.read_to_string(&mut words);
                let words = words.lines().last().unwrap_or_default().trim().to_owned();
                self.health = Health::Stopped(if words.is_empty() {
                    format!("The recorder ended: {status}.")
                } else {
                    words
                });
                return;
            }
            Ok(None) => {}
            Err(error) => {
                self.health = Health::Stopped(splat_content::file_fault::cause(&error));
                return;
            }
        }
        let size = fs::metadata(self.path()).map_or(0, |metadata| metadata.len());
        if size > self.size {
            self.size = size;
            self.grew = now;
            let peak = last_second_peak(self.path(), size);
            if peak.is_some_and(|peak| peak >= SILENCE_PEAK) {
                self.heard = now;
                self.heard_at = crate::frame_clock::now();
                self.hearing = true;
                self.health = Health::Hearing;
            } else if now.duration_since(self.heard) >= SILENT_AFTER {
                self.health = Health::Silent;
            } else if self.health == Health::Stalled {
                self.health = Health::Starting;
            }
        } else if now.duration_since(self.grew) >= STALLED_AFTER {
            self.health = Health::Stalled;
        }
    }

    pub(crate) fn finishing(&self) -> bool {
        matches!(self.capture, Capture::Finishing { .. })
    }

    pub(crate) fn stalled(&self) -> bool {
        !self.finishing() && matches!(self.health(), Health::Stalled | Health::Stopped(_))
    }

    pub(crate) fn restarting(&self) -> bool {
        matches!(
            self.capture,
            Capture::Finishing {
                restart: Some(_),
                ..
            }
        )
    }

    pub(crate) fn restart_after_stop(&mut self, next: Option<Restart>) {
        if let Capture::Finishing { restart, .. } = &mut self.capture {
            *restart = next;
        }
    }

    #[cfg(test)]
    pub(crate) fn delay_stop(&mut self) -> mpsc::Sender<()> {
        assert!(matches!(self.capture, Capture::Simulated));
        let (tx, rx) = mpsc::channel();
        self.capture = Capture::Delayed(rx);
        tx
    }

    /// Ask for a stop. A slow child keeps its live row until the worker has reaped it.
    /// Nothing can process, remove or repair a file the child is still writing.
    pub(crate) fn try_stop(&mut self) -> Option<Finished> {
        self.finish(false)
    }

    /// A caller leaving the app waits for the child and publishes before returning.
    pub fn stop(mut self) -> PathBuf {
        self.finish(true).expect("a live recording").path
    }

    fn finish(&mut self, wait: bool) -> Option<Finished> {
        let mut restart = None;
        match std::mem::replace(&mut self.capture, Capture::Done) {
            Capture::Child { mut child, .. } => {
                interrupt(&mut child);
                if wait {
                    reap(child);
                } else {
                    self.capture = Capture::Finishing {
                        worker: std::thread::spawn(move || reap(child)),
                        restart: None,
                    };
                    return None;
                }
            }
            Capture::Finishing {
                worker,
                restart: next,
            } => {
                if !wait && !worker.is_finished() {
                    self.capture = Capture::Finishing {
                        worker,
                        restart: next,
                    };
                    return None;
                }
                let _ = worker.join();
                restart = next;
            }
            Capture::Done => return None,
            #[cfg(any(test, feature = "test-support"))]
            Capture::Simulated => {}
            #[cfg(test)]
            Capture::Delayed(rx) => {
                self.capture = Capture::Finishing {
                    worker: std::thread::spawn(move || {
                        let _ = rx.recv_timeout(STOP_WAIT);
                    }),
                    restart: None,
                };
                return self.finish(wait);
            }
        }
        Some(Finished {
            path: self.file.publish(),
            restart,
        })
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.finish(true);
    }
}

fn interrupt(child: &mut Child) {
    if matches!(child.try_wait(), Ok(None)) {
        // SAFETY: `kill` takes a PID and a signal. The child has not been reaped.
        unsafe {
            libc::kill(child.id() as i32, libc::SIGINT);
        }
    }
}

fn exited(child: &mut Child, limit: Duration) -> bool {
    let waiting = Instant::now();
    while matches!(child.try_wait(), Ok(None)) {
        if waiting.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait().is_ok()
}

fn reap(mut child: Child) {
    if !exited(&mut child, STOP_WAIT) {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn last_second_peak(path: &Path, size: u64) -> Option<i32> {
    let mut file = fs::File::open(path).ok()?;
    let length = BYTES_PER_SECOND.min(size.saturating_sub(WAV_HEADER as u64)) & !1;
    if length == 0 {
        return None;
    }
    let start = (size - length).max(WAV_HEADER as u64);
    // Stay on a sample boundary, counted from the end of a plain 44-byte header.
    let start = start + (start - WAV_HEADER as u64) % 2;
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::with_capacity(length as usize);
    file.take(length).read_to_end(&mut bytes).ok()?;
    amplitudes(&bytes).max().map(i32::from)
}

/// Magnitudes of complete 16-bit PCM samples. A live recording can end mid-sample.
fn amplitudes(bytes: &[u8]) -> impl Iterator<Item = u16> {
    let (samples, _) = bytes.as_chunks::<2>();
    samples
        .iter()
        .map(|&sample| i16::from_le_bytes(sample).unsigned_abs())
}

const WAV_HEADER: usize = 44;

fn wav_header(data_length: u32, rate: u32, channels: u16, bits: u16) -> [u8; WAV_HEADER] {
    let align = channels * (bits / 8);
    let mut header = [0; WAV_HEADER];
    header[0..4].copy_from_slice(b"RIFF");
    header[4..8].copy_from_slice(&(data_length + 36).to_le_bytes());
    header[8..16].copy_from_slice(b"WAVEfmt ");
    header[16..20].copy_from_slice(&16_u32.to_le_bytes());
    header[20..22].copy_from_slice(&1_u16.to_le_bytes());
    header[22..24].copy_from_slice(&channels.to_le_bytes());
    header[24..28].copy_from_slice(&rate.to_le_bytes());
    header[28..32].copy_from_slice(&(rate * u32::from(align)).to_le_bytes());
    header[32..34].copy_from_slice(&align.to_le_bytes());
    header[34..36].copy_from_slice(&bits.to_le_bytes());
    header[36..40].copy_from_slice(b"data");
    header[40..44].copy_from_slice(&data_length.to_le_bytes());
    header
}

pub fn wav_bytes(samples: &[i16]) -> Vec<u8> {
    let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    let mut bytes = wav_header(data.len() as u32, SAMPLE_RATE, 1, 16).to_vec();
    bytes.extend(data);
    bytes
}

/// Where a WAV file's sound is, whatever else its recorder put in the file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub data_start: u64,
    pub data_length: u64,
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
    /// The header gave the length as zero or past the file's end.
    pub header_wrong: bool,
    data_length_offset: u64,
}

impl Layout {
    pub fn read(path: &Path) -> Result<Self, String> {
        Self::of(
            &mut fs::File::open(path).map_err(splat_content::file_fault::on_read(path))?,
            path,
        )
    }

    /// The layout of the WAV bytes `file` reads, from its start to its end. `path` names the
    /// file in a fault's words.
    fn of(file: &mut (impl Read + Seek), path: &Path) -> Result<Self, String> {
        let fault = splat_content::file_fault::on_read(path);
        let size = file.seek(SeekFrom::End(0)).map_err(&fault)?;
        file.seek(SeekFrom::Start(0)).map_err(&fault)?;
        let mut start = [0; 12];
        file.read_exact(&mut start)
            .map_err(|_| "The recording is too short to read.".to_owned())?;
        if &start[0..4] != b"RIFF" || &start[8..12] != b"WAVE" {
            return Err("The recording is not a WAV file.".into());
        }
        let mut format = None;
        let mut position = 12;
        while position + 8 <= size {
            file.seek(SeekFrom::Start(position)).map_err(&fault)?;
            let mut head = [0; 8];
            file.read_exact(&mut head).map_err(&fault)?;
            let length = u64::from(u32::from_le_bytes([head[4], head[5], head[6], head[7]]));
            match &head[0..4] {
                b"fmt " => {
                    let mut body = [0; 16];
                    file.read_exact(&mut body).map_err(&fault)?;
                    format = Some((
                        u16::from_le_bytes([body[0], body[1]]),
                        u16::from_le_bytes([body[2], body[3]]),
                        u32::from_le_bytes([body[4], body[5], body[6], body[7]]),
                        u16::from_le_bytes([body[14], body[15]]),
                    ));
                }
                b"data" => {
                    let (code, channels, rate, bits) =
                        format.ok_or("The recording has no format before its sound.")?;
                    // 0xFFFE is the extensible form of the same PCM.
                    if !matches!(code, 1 | 0xFFFE) || bits == 0 || channels == 0 || rate == 0 {
                        return Err("The recording is not plain PCM audio.".into());
                    }
                    let data_start = position + 8;
                    let rest = size - data_start;
                    let header_wrong = length == 0 || length > rest;
                    return Ok(Self {
                        data_start,
                        data_length: if header_wrong { rest } else { length },
                        rate,
                        channels,
                        bits,
                        header_wrong,
                        data_length_offset: position + 4,
                    });
                }
                _ => {}
            }
            position += 8 + length + (length & 1);
        }
        Err("The recording has no sound in it.".into())
    }

    pub fn byte_rate(&self) -> u64 {
        u64::from(self.rate) * u64::from(self.channels) * u64::from(self.bits / 8)
    }

    pub fn seconds(&self) -> u64 {
        self.data_length / self.byte_rate().max(1)
    }

    fn block(&self) -> u64 {
        u64::from(self.channels) * u64::from(self.bits / 8)
    }

    /// Divide the sound into parts, each at most `seconds` long and `max_bytes` as a file.
    /// A cut in a sentence loses words, so each cut goes to the quietest moment shortly
    /// before the limit. The same file always gives the same parts, so a transcript resumes.
    /// Parts are whole frames (`Part`): a trailing piece of a frame, which a cut-off recording
    /// can end with, is no sound and is in no part's audio. It still counts where a cut is due,
    /// as it always has: a saved transcript's part count is of these parts, and a resume that
    /// counted otherwise would transcribe again over the DM's corrections.
    pub fn parts(&self, path: &Path, seconds: u64, max_bytes: u64) -> Result<Vec<Part>, String> {
        let block = self.block().max(1);
        let limit = (self.byte_rate() * seconds).min(max_bytes.saturating_sub(WAV_HEADER as u64));
        let limit = (limit / block).max(1);
        let frames = self.data_length / block;
        let mut file = fs::File::open(path).map_err(splat_content::file_fault::on_read(path))?;
        let mut parts = Vec::new();
        let mut start = 0;
        // Whether a cut is due is decided on the sound's bytes, the trailing piece too.
        while start * block < self.data_length {
            if self.data_length - start * block <= limit * block {
                parts.push(Part {
                    start,
                    length: frames - start,
                });
                break;
            }
            let length = limit - self.quiet_offset(&mut file, path, start, limit)?;
            parts.push(Part { start, length });
            start += length;
        }
        Ok(parts)
    }

    /// How far before the limit to cut, in frames (`start` and `limit` are frames too).
    fn quiet_offset(
        &self,
        file: &mut fs::File,
        path: &Path,
        start: u64,
        limit: u64,
    ) -> Result<u64, String> {
        let fault = splat_content::file_fault::on_read(path);
        if self.bits != 16 {
            return Ok(0);
        }
        let block = self.block();
        let (start, limit) = (start * block, limit * block);
        let reach = (self.byte_rate() * CUT_SEARCH_SECONDS).min(limit / 2);
        let reach = reach - reach % block;
        let frame = (self.byte_rate() / 10).max(block);
        let frame = frame - frame % block;
        if reach < frame {
            return Ok(0);
        }
        file.seek(SeekFrom::Start(self.data_start + start + limit - reach))
            .map_err(&fault)?;
        let mut bytes = vec![0; reach as usize];
        file.read_exact(&mut bytes).map_err(&fault)?;
        // The latest frame wins a tie, so that silence costs no length.
        let quietest = bytes
            .chunks_exact(frame as usize)
            .enumerate()
            .min_by_key(|(index, samples)| {
                let loudness: u64 = amplitudes(samples).map(u64::from).sum();
                (loudness, usize::MAX - index)
            })
            .map_or(0, |(index, _)| index as u64);
        // Cut in the middle of the quiet frame. Each term is whole frames, so the cut is too.
        Ok((reach - (quietest * frame + frame / 2 - (frame / 2) % block)) / block)
    }

    /// One part, as a complete WAV file of its own.
    pub fn read_part(&self, path: &Path, part: Part) -> Result<Vec<u8>, String> {
        let fault = splat_content::file_fault::on_read(path);
        let mut file = fs::File::open(path).map_err(&fault)?;
        let block = self.block().max(1);
        let (start, length) = (part.start * block, part.length * block);
        file.seek(SeekFrom::Start(self.data_start + start))
            .map_err(&fault)?;
        let mut bytes = wav_header(length as u32, self.rate, self.channels, self.bits).to_vec();
        file.take(length).read_to_end(&mut bytes).map_err(&fault)?;
        Ok(bytes)
    }

    /// When a part starts in the recording.
    pub fn seconds_at(&self, part: Part) -> u64 {
        let rate = self.byte_rate().max(1);
        (part.start * self.block().max(1) + rate / 2) / rate
    }
}

/// A stretch of a recording's sound, in whole frames (one sample of each channel) from the start
/// of the sound. Only `Layout::parts` makes one, so no part starts or ends inside a sample:
///
/// ```compile_fail,E0451
/// let _ = splat_sessions_ui::recording::Part { start: 0, length: 3 }; // <- three bytes: half a sample
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    start: u64,
    length: u64,
}

impl Part {
    /// How many frames the part holds.
    pub fn frames(self) -> u64 {
        self.length
    }
}

/// Write the true lengths into a header that a recorder left wrong. The lengths are measured
/// and written through one handle (`file_batch::wav`), so they reach only the file they were
/// measured from: a recording that a sync puts at the path meanwhile keeps its bytes.
fn repair_header(path: &Path) -> Result<(), String> {
    splat_campaign::file_batch::wav::repair_lengths(path, |file| {
        let layout = Layout::of(file, path)?;
        Ok((
            (),
            layout
                .header_wrong
                .then(|| splat_campaign::file_batch::wav::Lengths {
                    riff: u32::try_from(layout.data_start - 8 + layout.data_length)
                        .unwrap_or(u32::MAX),
                    data_at: layout.data_length_offset,
                    data: u32::try_from(layout.data_length).unwrap_or(u32::MAX),
                }),
        ))
    })
}

/// The most bytes a recording with no audio has: a header, with room for extra chunks. A larger
/// file is not read as empty, and stays.
const EMPTY_AT_MOST: u64 = 64 * 1024;

/// A recording file with no audio in it, as one check read it: its exact bytes (a few dozen).
/// Its removal goes only while the file still holds them (`file_batch::write`), so audio that a
/// sync puts at the path after the check stays.
pub struct Empty {
    path: PathBuf,
    bytes: Vec<u8>,
}

impl Empty {
    /// The file at `path`, when it holds no audio: no byte at all, or a WAV header that parses and
    /// a data part with no whole frame. A file that does not parse, or is larger, is not empty and
    /// stays. One open, and one read of at most `EMPTY_AT_MOST` bytes and one more (so a larger
    /// file is known without reading it all). A missing file is not one.
    pub fn check(path: &Path) -> Option<Self> {
        let mut bytes = Vec::new();
        fs::File::open(path)
            .ok()?
            .take(EMPTY_AT_MOST + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > EMPTY_AT_MOST {
            return None;
        }
        // A recorder stopped before its first byte leaves a file with nothing in it.
        if bytes.is_empty() {
            return Some(Self {
                path: path.to_owned(),
                bytes,
            });
        }
        let layout = Layout::of(&mut io::Cursor::new(&bytes), Path::new("")).ok()?;
        let frame = u64::from(layout.channels) * u64::from(layout.bits).div_ceil(8);
        (layout.data_length < frame.max(1)).then(|| Self {
            path: path.to_owned(),
            bytes,
        })
    }

    /// Removes the file while it holds the bytes the check read. Whether it went.
    pub fn remove(self) -> bool {
        use splat_campaign::file_batch::{OwnFile, Written, remove_read};
        matches!(
            remove_read(&self.path, &self.bytes).forget_own(OwnFile::EmptyRecording),
            Written::Done(()) | Written::Unsynced((), _)
        )
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn sources_leave_out_what_only_hears_the_computer() {
        let text = "Source #54\n\tName: alsa_output.analog-stereo.monitor\n\tDescription: Monitor of Speakers\n\
                    Source #55\n\tState: IDLE\n\tName: alsa_input.analog-stereo\n\tDescription: Built-in Audio\n\
                    Source #60\n\tName: usb_mic\n";
        assert_eq!(
            parse_sources(text),
            [
                Input {
                    name: "alsa_input.analog-stereo".into(),
                    description: "Built-in Audio".into()
                },
                Input {
                    name: "usb_mic".into(),
                    description: "usb_mic".into()
                },
            ]
        );
    }

    #[test]
    fn each_recorder_is_asked_for_the_same_audio() {
        let args = |tool: Tool, input, path| {
            tool.capture_command(input, path)
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(
            args(Tool::PwRecord, Some("usb"), Some(Path::new("out.wav"))),
            "--rate 16000 --channels 1 --format s16 --target usb --properties { node.dont-fallback = true } out.wav"
        );
        assert_eq!(
            args(Tool::Parecord, Some("usb"), Some(Path::new("out.wav"))),
            "--rate=16000 --channels=1 --format=s16le --file-format=wav --device=usb out.wav"
        );
        assert_eq!(
            args(Tool::Arecord, None, Some(Path::new("out.wav"))),
            "-q -f S16_LE -r 16000 -c 1 -t wav out.wav"
        );
        assert_eq!(
            args(Tool::PwRecord, Some("usb"), None),
            "--rate 16000 --channels 1 --format s16 --target usb --properties { node.dont-fallback = true } --raw -"
        );
        assert_eq!(
            args(Tool::Parecord, Some("usb"), None),
            "--rate=16000 --channels=1 --format=s16le --raw --device=usb"
        );
        assert_eq!(
            args(Tool::Arecord, None, None),
            "-q -f S16_LE -r 16000 -c 1 -t raw"
        );
    }

    #[test]
    fn layout_finds_the_sound_after_other_chunks() {
        let dir = tempfile::tempdir().unwrap();
        let plain = wav_bytes(&[1, 2, 3, 4]);
        // A recorder can put a chunk of odd length before the data. It is padded.
        let mut extra = plain[..36].to_vec();
        extra.extend(b"LIST");
        extra.extend(3_u32.to_le_bytes());
        extra.extend(b"abc\0");
        extra.extend(&plain[36..]);
        let path = write(dir.path(), "extra.wav", &extra);
        let layout = Layout::read(&path).unwrap();
        assert_eq!(layout.data_start, 56);
        assert_eq!(layout.data_length, 8);
        assert_eq!((layout.rate, layout.channels, layout.bits), (16_000, 1, 16));
    }

    #[test]
    fn a_header_left_wrong_by_a_crash_is_repaired() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = wav_bytes(&[5; 100]);
        bytes[40..44].copy_from_slice(&0_u32.to_le_bytes());
        bytes[4..8].copy_from_slice(&0_u32.to_le_bytes());
        let path = write(dir.path(), "crash.wav", &bytes);
        assert_eq!(Layout::read(&path).unwrap().data_length, 200);
        repair_header(&path).unwrap();
        let fixed = fs::read(&path).unwrap();
        assert_eq!(fixed, wav_bytes(&[5; 100]));
        assert!(!Layout::read(&path).unwrap().header_wrong);
    }

    /// A4: the clean-up of an empty recording reads the file once; audio that a sync puts at the
    /// path after that check stays.
    #[test]
    fn an_empty_recording_goes_only_while_it_is_what_the_check_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "night.wav", &wav_bytes(&[]));
        assert!(Empty::check(&write(dir.path(), "full.wav", &wav_bytes(&[5; 100]))).is_none());
        // Only a parse that shows no frame is empty: a short WAV the parser does not take (here
        // not plain PCM) is not, and stays. A file with no byte at all is empty.
        let mut float = wav_bytes(&[5; 10]);
        float[20] = 3;
        assert!(
            Empty::check(&write(dir.path(), "float.wav", &float)).is_none(),
            "a WAV that does not parse is not empty"
        );
        assert!(Empty::check(&write(dir.path(), "nothing.wav", &[])).is_some());
        let empty = Empty::check(&path).expect("a header with no audio");
        let synced = dir.path().join("synced.wav");
        fs::write(&synced, wav_bytes(&[7; 100])).unwrap();
        fs::rename(&synced, &path).unwrap();
        assert!(
            !empty.remove(),
            "the synced recording is not what the check read"
        );
        assert_eq!(fs::read(&path).unwrap(), wav_bytes(&[7; 100]));
        // With no change since the check, the empty file goes.
        let path = write(dir.path(), "again.wav", &wav_bytes(&[]));
        assert!(Empty::check(&path).expect("empty").remove());
        assert!(!path.exists());
    }

    #[test]
    fn what_is_not_a_recording_is_refused_with_words() {
        let dir = tempfile::tempdir().unwrap();
        for (bytes, words) in [
            (&b"RIFF"[..], "too short"),
            (&b"not a wave file at all"[..], "not a WAV"),
            (&b"RIFF\0\0\0\0WAVEjunk\0\0\0\0"[..], "no sound"),
        ] {
            let path = write(dir.path(), "bad.wav", bytes);
            let error = Layout::read(&path).unwrap_err();
            assert!(error.contains(words), "{error}");
        }
    }

    // RIFF with a 16-byte PCM format chunk and no optional chunks.
    fn pcm16_header(rate: u32, channels: u16, payload: usize) -> Vec<u8> {
        let payload = u32::try_from(payload).unwrap();
        let frame = channels * 2;
        let mut header = b"RIFF".to_vec();
        header.extend((payload + 36).to_le_bytes());
        header.extend(b"WAVEfmt \x10\0\0\0\x01\0");
        header.extend(channels.to_le_bytes());
        header.extend(rate.to_le_bytes());
        header.extend((rate * u32::from(frame)).to_le_bytes());
        header.extend(frame.to_le_bytes());
        header.extend(b"\x10\0data");
        header.extend(payload.to_le_bytes());
        header
    }

    #[test]
    fn parts_preserve_whole_frames_and_obey_both_limits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sound.wav");
        // Both frame widths must survive a time cut and a byte cut. One row ties the limits.
        for (rate, channels, seconds, byte_frames) in [
            (8_000_u32, 1_u16, 1_u64, 4_000),
            (8_000, 2, 1, 8_000),
            (16_000, 1, 2, 48_000),
            (16_000, 2, 1, 24_000),
            (16_000, 2, 2, 4_000),
        ] {
            let frame = usize::from(channels) * 2;
            let time_frames = seconds as usize * rate as usize;
            let bytes = 44 + byte_frames * frame;
            let boundary = time_frames.min(byte_frames);
            for frames in [boundary - 1, boundary, boundary + 1] {
                for tail in [0, frame - 1] {
                    let payload: Vec<u8> = (0..frames * frame + tail)
                        .map(|at| ((at * 29 + at / 251) % 256) as u8)
                        .collect();
                    let mut source = pcm16_header(rate, channels, payload.len());
                    source.extend_from_slice(&payload);
                    fs::write(&path, source).unwrap();
                    let layout = Layout::read(&path).unwrap();
                    let parts = layout.parts(&path, seconds, bytes as u64).unwrap();
                    let case = (rate, channels, seconds, bytes, frames, tail);
                    if payload.len() <= boundary * frame {
                        assert_eq!(parts.len(), 1, "{case:?}: fits in one part");
                    }
                    let mut joined = Vec::new();
                    for &part in &parts {
                        let samples = part.frames() as usize * frame;
                        let clip = layout.read_part(&path, part).unwrap();
                        assert_eq!(clip.len(), 44 + samples, "{case:?}");
                        assert!(clip.len() <= bytes, "{case:?}");
                        assert!(part.frames() <= time_frames as u64, "{case:?}");
                        assert_eq!(
                            &clip[..44],
                            pcm16_header(rate, channels, samples).as_slice(),
                            "{case:?}"
                        );
                        joined.extend_from_slice(&clip[44..]);
                    }
                    assert_eq!(joined.as_slice(), &payload[..frames * frame], "{case:?}");
                    assert_eq!(
                        layout.parts(&path, seconds, bytes as u64).unwrap(),
                        parts,
                        "{case:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_partial_frame_at_the_cap_keeps_the_transcripts_part_count() {
        let dir = tempfile::tempdir().unwrap();
        let payload = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
        let mut source = pcm16_header(8_000, 2, payload.len());
        source.extend(payload);
        let path = write(dir.path(), "partial.wav", &source);
        let layout = Layout::read(&path).unwrap();
        // Two complete stereo frames fit. The partial frame still made a second part
        // in a saved transcript's count. Its own WAV has no audio.
        let parts = layout.parts(&path, 1, 52).unwrap();
        let frames: Vec<_> = parts.iter().copied().map(Part::frames).collect();
        assert_eq!(frames, [2, 0]);
        assert_eq!(
            layout.read_part(&path, parts[1]).unwrap(),
            pcm16_header(8_000, 2, 0)
        );
    }

    #[test]
    fn a_cut_goes_to_the_quiet_moment_and_repeats_exactly() {
        let dir = tempfile::tempdir().unwrap();
        // Speech everywhere, but for a pause near 50 seconds, inside the search before 60.
        let mut samples = vec![4000_i16; 16_000 * 90];
        samples[16_000 * 50..16_000 * 51].fill(0);
        let path = write(dir.path(), "talk.wav", &wav_bytes(&samples));
        let layout = Layout::read(&path).unwrap();
        let parts = layout.parts(&path, 60, 24_000_000).unwrap();
        assert_eq!(parts.len(), 2);
        // One channel: a frame is a sample.
        let cut = parts[0].frames();
        assert!(
            (16_000 * 50..16_000 * 51).contains(&cut),
            "cut at sample {cut}"
        );
        assert_eq!(layout.seconds_at(parts[1]), 51);
        assert_eq!(layout.parts(&path, 60, 24_000_000).unwrap(), parts);
    }

    #[test]
    fn silence_costs_a_part_no_length() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "quiet.wav", &wav_bytes(&vec![0; 16_000 * 90]));
        let layout = Layout::read(&path).unwrap();
        let parts = layout.parts(&path, 60, 24_000_000).unwrap();
        // Within one 100 ms frame of the limit.
        let second = u64::from(SAMPLE_RATE);
        assert!(parts[0].frames() >= 60 * second - second / 10);
    }

    #[test]
    fn a_size_limit_also_bounds_a_part() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "a.wav", &wav_bytes(&[1; 1000]));
        let layout = Layout::read(&path).unwrap();
        // 145 bytes less the 44-byte header is 101, so 100 bytes of samples fit.
        let parts = layout.parts(&path, 600, 145).unwrap();
        assert_eq!(parts.len(), 20);
        assert_eq!(layout.read_part(&path, parts[0]).unwrap().len(), 144);
    }

    #[test]
    fn the_peak_tells_silence_from_sound() {
        let dir = tempfile::tempdir().unwrap();
        let quiet = write(dir.path(), "q.wav", &wav_bytes(&[3; 40_000]));
        let size = fs::metadata(&quiet).unwrap().len();
        assert_eq!(last_second_peak(&quiet, size), Some(3));
        let mut samples = vec![3; 40_000];
        samples[39_000] = -9000;
        let loud = write(dir.path(), "l.wav", &wav_bytes(&samples));
        assert_eq!(last_second_peak(&loud, size), Some(9000));
    }

    /// A real child process, with no microphone: a script stands in for the recorder.
    fn script(dir: &Path, body: &str) -> Command {
        let path = dir.join("recorder.sh");
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        let mut command = Command::new("sh");
        command.arg(path);
        command
    }

    #[test]
    fn stop_lets_the_recorder_finish_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.wav");
        let header = wav_bytes(&[7; 4]);
        fs::write(dir.path().join("final.wav"), &header).unwrap();
        let file = RecordingFile::new(path.clone()).unwrap();
        let body = format!(
            "cd '{}'\ntrap 'cp final.wav \"{}\"; exit 0' INT\nwhile :; do sleep 0.05; done",
            dir.path().display(),
            file.private.display()
        );
        let recorder = Recorder::spawn(script(dir.path(), &body), file).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(recorder.stop(), path);
        assert_eq!(fs::read(&path).unwrap(), header);
    }

    #[test]
    fn a_recorder_that_ends_by_itself_is_reported_with_its_own_words() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.wav");
        let mut recorder = Recorder::spawn(
            script(dir.path(), "echo 'no such device' >&2\nexit 3"),
            RecordingFile::new(path).unwrap(),
        )
        .unwrap();
        let waiting = Instant::now();
        while !matches!(recorder.health(), Health::Stopped(_)) {
            assert!(waiting.elapsed() < Duration::from_secs(5));
            recorder.checked = Instant::now() - CHECK_EVERY;
            recorder.poll();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            recorder.health(),
            &Health::Stopped("no such device".to_owned())
        );
    }

    /// Round 30 B7d: `Hearing sound` ends `HEARD_FOR` after the last sound by the frame clock,
    /// so a test's frames decide when the word turns to `Quiet`. Ruling L9: it ends in the
    /// owner update (`expire`, on every frame, simulated capture too), which says the time left
    /// for a repaint; the reader reads no clock.
    #[test]
    fn hearing_ends_by_the_frame_clock() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder =
            Recorder::start(Tool::Simulated, None, dir.path().join("out.wav")).unwrap();
        crate::frame_clock::set(10.0);
        recorder.simulate_health(Health::Hearing);
        crate::frame_clock::set(14.5);
        let left = recorder.expire();
        assert!(
            recorder.heard_just_now(),
            "4.5 s of frames later it still hears"
        );
        assert!(
            left.is_some_and(|left| (left.as_secs_f64() - 0.5).abs() < 1e-9),
            "a repaint at its end, 0.5 s on: {left:?}"
        );
        crate::frame_clock::set(15.0);
        assert!(recorder.heard_just_now(), "no reader ends it");
        assert_eq!(recorder.expire(), None);
        assert!(
            !recorder.heard_just_now(),
            "5 s of frames later the owner update has made it quiet"
        );
    }

    #[test]
    fn a_file_that_stops_growing_is_stalled() {
        let dir = tempfile::tempdir().unwrap();
        let file = RecordingFile::new(dir.path().join("out.wav")).unwrap();
        fs::write(&file.private, wav_bytes(&[3; 100])).unwrap();
        let mut recorder = Recorder::spawn(script(dir.path(), "exec sleep 30"), file).unwrap();
        recorder.checked = Instant::now() - CHECK_EVERY;
        recorder.poll();
        // A quiet moment is normal at a table, and says nothing yet.
        assert_eq!(recorder.health(), &Health::Starting);
        recorder.size = 0;
        recorder.heard = Instant::now() - SILENT_AFTER;
        recorder.checked = Instant::now() - CHECK_EVERY;
        recorder.poll();
        assert_eq!(recorder.health(), &Health::Silent);
        recorder.checked = Instant::now() - CHECK_EVERY;
        recorder.grew = Instant::now() - STALLED_AFTER;
        recorder.poll();
        assert_eq!(recorder.health(), &Health::Stalled);
    }

    #[test]
    fn dropping_a_recorder_stops_the_process() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("stopped");
        let body = format!(
            "trap 'touch \"{}\"; exit 0' INT\nwhile :; do sleep 0.05; done",
            marker.display()
        );
        let recorder = Recorder::spawn(
            script(dir.path(), &body),
            RecordingFile::new(dir.path().join("out.wav")).unwrap(),
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(200));
        drop(recorder);
        assert!(marker.exists());
    }

    #[test]
    fn test_builds_simulate_and_start_no_process() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("out.wav");
        let recorder = Recorder::start(Tool::Simulated, None, path.clone()).unwrap();
        assert_eq!(recorder.stop(), path);
        assert_eq!(Layout::read(&path).unwrap().seconds(), 1);

        // A sync can take the chosen name while the microphone is open. Its WAV has a
        // broken header of its own, which the recorder must leave exactly as it arrived.
        let next = path.with_file_name("next.wav");
        let recorder = Recorder::start(Tool::Simulated, None, next.clone()).unwrap();
        let private = recorder.path().to_owned();
        let mut outside = wav_bytes(&[2; 100]);
        outside[40..44].fill(0);
        fs::write(&next, &outside).unwrap();
        drop(recorder);
        assert!(
            fs::read(&next).unwrap() == outside && !private.exists(),
            "the recorder repairs and publishes only its private WAV"
        );
        assert_eq!(
            fs::read(path.with_file_name("next (2).wav")).unwrap(),
            fs::read(path).unwrap()
        );

        let base = next.with_file_name("2026-01-01 19-00.wav");
        let second = next.with_file_name("2026-01-01 19-00 (2).wav");
        fs::write(
            crate::processing::transcript_path(&base),
            "Previous recording",
        )
        .unwrap();
        let recorder = Recorder::start(Tool::Simulated, None, base).unwrap();
        assert_eq!(
            recorder.destination(),
            second,
            "an orphan transcript reserves its name"
        );
        fs::write(second.with_extension("state.txt"), "Failed earlier").unwrap();
        assert_eq!(
            recorder.stop(),
            next.with_file_name("2026-01-01 19-00 (3).wav"),
            "a late status also reserves its name"
        );
    }
}
