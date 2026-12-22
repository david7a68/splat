//! Audio capture for a session. The host's own recorder writes 16 kHz mono PCM as a child process,
//! and stops if the app dies. Test builds start no process and touch no microphone.
use splat_campaign::file_batch::{self, wav};
use splat_content::file_fault;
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
const SILENCE_PEAK: u16 = 180;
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
    /// A fixed file, and no process.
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

    /// Record to a WAV file, or raw PCM to stdout for the level check.
    fn capture_command(self, input: Option<&str>, path: Option<&Path>) -> Command {
        let wav = path.is_some();
        let args = match self {
            Self::Parecord if wav => "--rate=16000 --channels=1 --format=s16le --file-format=wav",
            Self::Parecord => "--rate=16000 --channels=1 --format=s16le --raw",
            Self::Arecord if wav => "-q -f S16_LE -r 16000 -c 1 -t wav",
            Self::Arecord => "-q -f S16_LE -r 16000 -c 1 -t raw",
            _ => "--rate 16000 --channels 1 --format s16",
        };
        let mut command = host_command(self.name());
        command.args(args.split(' '));
        match (self, input) {
            (Self::Parecord, Some(input)) => {
                command.arg(format!("--device={input}"));
            }
            (Self::PwRecord, Some(input)) => {
                // Without this, a missing input falls back to another microphone.
                let stay = "{ node.dont-fallback = true }";
                command.args(["--target", input, "--properties", stay]);
            }
            _ => {}
        }
        if let Some(path) = path {
            command.arg(path);
        } else if self == Self::PwRecord {
            // Without `--raw`, stdout starts with a header that sounds loud even in silence.
            command.args(["--raw", "-"]);
        }
        command
    }

    /// Listen for two seconds, and say whether there was sound. A device can open and never
    /// supply samples, so it stops after three.
    #[cfg(not(any(test, feature = "test-support")))]
    pub fn check_input(self, input: Option<&str>) -> Option<bool> {
        let mut command = self.capture_command(input, None);
        stop_with_parent(&mut command);
        let command = command.stdin(Stdio::null()).stderr(Stdio::null());
        let mut child = command.stdout(Stdio::piped()).spawn().ok()?;
        let mut stream = child.stdout.take()?;
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let mut samples = vec![0; BYTES_PER_SECOND as usize * 2];
            if stream.read_exact(&mut samples).is_ok() {
                let _ = send.send(amplitudes(&samples).any(|peak| peak >= SILENCE_PEAK));
            }
        });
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

/// The development shell sets a library path to Nix, which host tools must not load.
fn host_command(program: &str) -> Command {
    let mut command = Command::new(program);
    command.env_remove("LD_LIBRARY_PATH");
    command
}

pub fn on_path(program: &str) -> bool {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&paths).any(|folder| folder.join(program).is_file())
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
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix("Name: ") {
            let (name, description) = (name.to_owned(), name.to_owned());
            inputs.push(Input { name, description });
        } else if let Some(description) = line.strip_prefix("Description: ")
            && let Some(input) = inputs.last_mut()
        {
            description.clone_into(&mut input.description);
        }
    }
    inputs.retain(|input| !input.name.ends_with(".monitor"));
    inputs
}

/// What this computer can record with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Probe {
    pub tool: Option<Tool>,
    pub inputs: Vec<Input>,
}

impl Probe {
    /// Inputs that share a description also show the part of the name that tells them apart.
    pub(crate) fn label_inputs(&mut self) {
        let mut groups = std::collections::BTreeMap::<_, Vec<_>>::new();
        for input in &mut self.inputs {
            let group = groups.entry(input.description.clone()).or_default();
            group.push(input);
        }
        for group in groups.into_values().filter(|group| group.len() > 1) {
            let first = group[0].name.clone();
            let shared = |name: &str| {
                let same = first.bytes().zip(name.bytes()).take_while(|(a, b)| a == b);
                same.count()
            };
            let shared = group.iter().map(|input| shared(&input.name)).min();
            let shared = &first.as_bytes()[..shared.unwrap_or(0)];
            let start = shared.iter().rposition(|byte| b".-_".contains(byte));
            let start = start.map_or(0, |at| at + 1);
            for input in group {
                input.description = format!("{} · {}", &input.name[start..], input.description);
            }
        }
    }
}

/// Look for a recorder and its inputs on a thread of its own, because it can block.
#[cfg(not(any(test, feature = "test-support")))]
pub fn probe() -> mpsc::Receiver<Probe> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let tools = [Tool::PwRecord, Tool::Parecord, Tool::Arecord];
        let tool = tools.into_iter().find(|tool| on_path(tool.name()));
        let mut pactl = host_command("pactl");
        let pactl = pactl.env("LC_ALL", "C").args(["list", "sources"]);
        let listed = pactl.stderr(Stdio::null()).output().ok();
        let listed = listed.filter(|output| output.status.success());
        let inputs = listed.map(|list| parse_sources(&String::from_utf8_lossy(&list.stdout)));
        let inputs = inputs.unwrap_or_default();
        let _ = tx.send(Probe { tool, inputs });
    });
    rx
}

#[cfg(any(test, feature = "test-support"))]
pub fn probe() -> mpsc::Receiver<Probe> {
    let (tx, rx) = mpsc::channel();
    let input = |name: &str, description: &str| Input {
        name: name.to_owned(),
        description: description.to_owned(),
    };
    let _ = tx.send(Probe {
        tool: Some(Tool::Simulated),
        inputs: vec![
            input("table.mic", "Table microphone"),
            input("desk.mic", "Desk microphone"),
        ],
    });
    rx
}

/// How the recording looks right now.
#[derive(Clone, Debug, PartialEq)]
pub enum Health {
    /// Nothing says yet whether sound arrives.
    Starting,
    Hearing,
    /// Only silence for a while. The input can be muted.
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

/// The files of one recording, by what follows its name. A result without audio still owns it.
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
    (1_u64..).filter_map(move |n| {
        let number = if n == 1 {
            String::new()
        } else {
            format!(" ({n})")
        };
        let named = |suffix: &str| base.with_file_name(format!("{stem}{number}{suffix}"));
        let mut taken = EXTENSIONS.iter().map(|suffix| named(suffix).try_exists());
        match taken.find(|taken| !matches!(taken, Ok(false))) {
            Some(Ok(_)) => None,
            Some(Err(error)) => Some(Err(error)),
            None => Some(Ok(named(".wav"))),
        }
    })
}

/// Only the private file reaches a recorder or the header repair. After a crash it is still on
/// the recording list. Its final name is a request, not a reservation.
struct RecordingFile {
    base: PathBuf,
    private: tempfile::TempPath,
    destination: PathBuf,
}

impl RecordingFile {
    fn new(base: PathBuf) -> Result<Self, String> {
        let parent = base.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(file_fault::on_make_folder(parent))?;
        let mut private = tempfile::Builder::new();
        let private = private.prefix(".splat-recording-").suffix(".wav");
        let private = private.tempfile_in(parent);
        let private = private
            .map_err(file_fault::on_write(&base))?
            .into_temp_path();
        let destination = vacant_names(&base)
            .next()
            .ok_or("No free recording name.")?;
        let destination = destination.map_err(file_fault::on_write(&base))?;
        Ok(Self {
            base,
            private,
            destination,
        })
    }

    /// If a sync took the name, try the next one. On any other failure the private WAV itself
    /// stays in the recording list.
    fn publish(&self) -> PathBuf {
        let _ = repair_header(&self.private);
        for path in vacant_names(&self.base).map_while(Result::ok) {
            match file_batch::move_new(&self.private, &path) {
                Ok(()) => return path,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(_) => break,
            }
        }
        self.private.to_path_buf()
    }
}

/// The input chosen when Record again was pressed, until the recorder before it has finished.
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
    /// The last sound on the frame clock, until `Hearing sound` ends.
    hearing: Option<f64>,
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

impl Recorder {
    /// Start a private capture beside the proposed path.
    pub fn start(tool: Tool, input: Option<&str>, path: PathBuf) -> Result<Self, String> {
        let file = RecordingFile::new(path)?;
        #[cfg(any(test, feature = "test-support"))]
        if tool == Tool::Simulated {
            let sound = wav_bytes(&vec![1000_i16; SAMPLE_RATE as usize]);
            file_batch::outside::write(&file.private, sound)
                .map_err(file_fault::on_write(&file.destination))?;
            let mut recorder = Self::with(Capture::Simulated, file);
            recorder.simulated_input = input.map(str::to_owned);
            return Ok(recorder);
        }
        Self::spawn(tool.capture_command(input, Some(&file.private)), file)
    }

    fn spawn(mut command: Command, file: RecordingFile) -> Result<Self, String> {
        stop_with_parent(&mut command);
        let log = Path::new("the recorder’s temporary log");
        let errors = tempfile::tempfile().map_err(file_fault::on_write(log))?;
        let stderr = errors.try_clone().map_err(file_fault::on_write(log))?;
        command.stdin(Stdio::null()).stdout(Stdio::null());
        let child = command.stderr(stderr).spawn().map_err(|error| {
            let program = command.get_program().to_string_lossy();
            file_fault::program_fault(&format!("{program} did not start"), &error)
        })?;
        Ok(Self::with(Capture::Child { child, errors }, file))
    }

    fn with(capture: Capture, mut file: RecordingFile) -> Self {
        // Once capture starts, a failure must never delete audio.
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
            hearing: Some(crate::frame_clock::now()),
            checked: now,
        }
    }

    pub fn path(&self) -> &Path {
        &self.file.private
    }

    pub(crate) fn destination(&self) -> &Path {
        &self.file.destination
    }

    /// How much audio is in the file, so that a clock on screen stops during a stall.
    pub fn seconds(&self) -> u64 {
        self.size.saturating_sub(WAV_HEADER) / BYTES_PER_SECOND
    }

    pub fn heard_just_now(&self) -> bool {
        self.hearing.is_some()
    }

    /// End `Hearing sound` some seconds after the last sound, on every frame. While it stands,
    /// the time left.
    pub fn expire(&mut self) -> Option<Duration> {
        let left = HEARD_FOR.as_secs_f64() - (crate::frame_clock::now() - self.hearing?);
        if left <= 0.0 {
            self.hearing = None;
            return None;
        }
        Some(Duration::from_secs_f64(left))
    }

    pub fn health(&self) -> &Health {
        &self.health
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_health(&mut self, health: Health) {
        self.hear(Instant::now());
        self.health = health;
    }

    fn hear(&mut self, now: Instant) {
        self.heard = now;
        self.hearing = Some(crate::frame_clock::now());
        self.health = Health::Hearing;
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
                let last = words.lines().last().map(str::trim);
                let last = last.filter(|words| !words.is_empty()).map(str::to_owned);
                let words = last.unwrap_or_else(|| format!("The recorder ended: {status}."));
                self.health = Health::Stopped(words);
                return;
            }
            Ok(None) => {}
            Err(error) => {
                self.health = Health::Stopped(file_fault::cause(&error));
                return;
            }
        }
        let size = fs::metadata(self.path()).map_or(0, |metadata| metadata.len());
        if size > self.size {
            self.size = size;
            self.grew = now;
            let peak = last_second_peak(self.path(), size);
            if peak.is_some_and(|peak| peak >= SILENCE_PEAK) {
                self.hear(now);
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
        !self.finishing() && matches!(self.health, Health::Stalled | Health::Stopped(_))
    }

    pub(crate) fn restarting(&self) -> bool {
        matches!(&self.capture, Capture::Finishing { restart, .. } if restart.is_some())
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

    /// Ask for a stop. A slow child keeps its live row until it has finished its file: nothing
    /// can process, remove or repair a file that it still writes.
    pub(crate) fn try_stop(&mut self) -> Option<Finished> {
        self.finish(false)
    }

    /// Wait for the child, for a caller that leaves the app.
    pub fn stop(mut self) -> PathBuf {
        self.finish(true).expect("a live recording").path
    }

    fn finish(&mut self, wait: bool) -> Option<Finished> {
        let (worker, restart) = match std::mem::replace(&mut self.capture, Capture::Done) {
            Capture::Child { mut child, .. } => {
                interrupt(&mut child);
                (Some(std::thread::spawn(move || reap(child))), None)
            }
            Capture::Finishing { worker, restart } => (Some(worker), restart),
            Capture::Done => return None,
            #[cfg(any(test, feature = "test-support"))]
            Capture::Simulated => (None, None),
            #[cfg(test)]
            Capture::Delayed(rx) => {
                let worker = std::thread::spawn(move || {
                    let _ = rx.recv_timeout(STOP_WAIT);
                });
                (Some(worker), None)
            }
        };
        if let Some(worker) = worker {
            if !wait && !worker.is_finished() {
                self.capture = Capture::Finishing { worker, restart };
                return None;
            }
            let _ = worker.join();
        }
        let path = self.file.publish();
        Some(Finished { path, restart })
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

fn reap(mut child: Child) {
    let waiting = Instant::now();
    while matches!(child.try_wait(), Ok(None)) && waiting.elapsed() < STOP_WAIT {
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn last_second_peak(path: &Path, size: u64) -> Option<u16> {
    let start = size.saturating_sub(BYTES_PER_SECOND).max(WAV_HEADER);
    // Stay on a sample boundary, counted from the end of a plain header.
    let start = start + start % 2;
    let mut file = fs::File::open(path).ok()?;
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(BYTES_PER_SECOND).read_to_end(&mut bytes).ok()?;
    amplitudes(&bytes).max()
}

/// Magnitudes of the whole 16-bit PCM samples. A live recording can end mid-sample.
fn amplitudes(bytes: &[u8]) -> impl Iterator<Item = u16> {
    let samples = bytes.as_chunks::<2>().0.iter();
    samples.map(|&sample| i16::from_le_bytes(sample).unsigned_abs())
}

const WAV_HEADER: u64 = 44;

fn wav_header(data_length: u32, rate: u32, channels: u16, bits: u16) -> Vec<u8> {
    let align = channels * (bits / 8);
    [
        &b"RIFF"[..],
        &(data_length + 36).to_le_bytes(),
        b"WAVEfmt ",
        &16_u32.to_le_bytes(),
        &1_u16.to_le_bytes(),
        &channels.to_le_bytes(),
        &rate.to_le_bytes(),
        &(rate * u32::from(align)).to_le_bytes(),
        &align.to_le_bytes(),
        &bits.to_le_bytes(),
        b"data",
        &data_length.to_le_bytes(),
    ]
    .concat()
}

pub fn wav_bytes(samples: &[i16]) -> Vec<u8> {
    let mut bytes = wav_header(samples.len() as u32 * 2, SAMPLE_RATE, 1, 16);
    bytes.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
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
}

/// The sound starts within these first bytes. A larger file is not read as empty.
const HEAD: u64 = 64 * 1024;

impl Layout {
    pub fn read(path: &Path) -> Result<Self, String> {
        let mut file = fs::File::open(path).map_err(file_fault::on_read(path))?;
        Self::of(&mut file, path)
    }

    fn of(file: &mut (impl Read + Seek), path: &Path) -> Result<Self, String> {
        let fault = file_fault::on_read(path);
        let size = file.seek(SeekFrom::End(0)).map_err(&fault)?;
        file.seek(SeekFrom::Start(0)).map_err(&fault)?;
        let mut head = Vec::new();
        file.take(HEAD).read_to_end(&mut head).map_err(&fault)?;
        Self::parse(&head, size)
    }

    /// The layout of a file of `size` bytes that starts with `head`.
    fn parse(head: &[u8], size: u64) -> Result<Self, String> {
        let number = |at: usize, width: usize| {
            let bytes = head.get(at..at + width)?.iter().rev();
            Some(bytes.fold(0, |number, byte| number << 8 | u32::from(*byte)))
        };
        if head.len() < 12 {
            return Err("The recording is too short to read.".into());
        }
        if !head.starts_with(b"RIFF") || &head[8..12] != b"WAVE" {
            return Err("The recording is not a WAV file.".into());
        }
        let mut format = None;
        let mut at = 12;
        while let (Some(kind), Some(length)) = (head.get(at..at + 4), number(at + 4, 4)) {
            at += 8;
            if kind == b"fmt " {
                format = Some(at);
            } else if kind == b"data" {
                let format = format.ok_or("The recording has no format before its sound.")?;
                let field = |at, width| number(format + at, width).unwrap_or(0);
                let (code, channels, rate, bits) =
                    (field(0, 2), field(2, 2), field(4, 4), field(14, 2));
                // 0xFFFE is the extensible form of the same PCM.
                if !matches!(code, 1 | 0xFFFE) || bits == 0 || channels == 0 || rate == 0 {
                    return Err("The recording is not plain PCM audio.".into());
                }
                let (data_start, length) = (at as u64, u64::from(length));
                let rest = size - data_start;
                let header_wrong = length == 0 || length > rest;
                return Ok(Self {
                    data_start,
                    data_length: if header_wrong { rest } else { length },
                    rate,
                    channels: channels as u16,
                    bits: bits as u16,
                    header_wrong,
                });
            }
            at += length.next_multiple_of(2) as usize;
        }
        Err("The recording has no sound in it.".into())
    }

    pub fn byte_rate(&self) -> u64 {
        u64::from(self.rate) * self.block()
    }

    pub fn seconds(&self) -> u64 {
        self.data_length / self.byte_rate()
    }

    /// The bytes of one frame: a sample of each channel.
    fn block(&self) -> u64 {
        (u64::from(self.channels) * u64::from(self.bits / 8)).max(1)
    }

    /// Divide the sound into parts, each at most `seconds` long and `max_bytes` as a file. Each
    /// cut goes to the quietest moment shortly before the limit, so that it parts no word. A
    /// saved transcript counts these parts: the same file must always give the same ones, also
    /// the empty one for a piece of a frame at the end.
    pub fn parts(&self, path: &Path, seconds: u64, max_bytes: u64) -> Result<Vec<Part>, String> {
        let block = self.block();
        let limit = (self.byte_rate() * seconds).min(max_bytes.saturating_sub(WAV_HEADER));
        let limit = (limit / block).max(1);
        let mut file = fs::File::open(path).map_err(file_fault::on_read(path))?;
        let mut parts = Vec::new();
        let mut start = 0;
        while start * block < self.data_length {
            let last = self.data_length - start * block <= limit * block;
            let length = if last {
                self.data_length / block - start
            } else {
                limit - self.quiet_offset(&mut file, path, start, limit)?
            };
            parts.push(Part { start, length });
            if last {
                break;
            }
            start += length;
        }
        Ok(parts)
    }

    /// How far before the limit to cut. Every number of `Part` and this one are in frames.
    fn quiet_offset(
        &self,
        file: &mut fs::File,
        path: &Path,
        start: u64,
        limit: u64,
    ) -> Result<u64, String> {
        let fault = file_fault::on_read(path);
        let block = self.block();
        let reach = u64::from(self.rate) * CUT_SEARCH_SECONDS;
        let reach = reach.min(limit / 2);
        // A tenth of a second.
        let step = (u64::from(self.rate) / 10).max(1);
        if self.bits != 16 || reach < step {
            return Ok(0);
        }
        let from = self.data_start + (start + limit - reach) * block;
        file.seek(SeekFrom::Start(from)).map_err(&fault)?;
        let mut bytes = vec![0; (reach * block) as usize];
        file.read_exact(&mut bytes).map_err(&fault)?;
        let steps = bytes.chunks_exact((step * block) as usize);
        let loudness = steps.map(|samples| amplitudes(samples).map(u64::from).sum::<u64>());
        // The latest one wins a tie, so that silence costs no length.
        let quietest = loudness
            .enumerate()
            .min_by_key(|(at, sum)| (*sum, usize::MAX - at));
        let quietest = quietest.map_or(0, |(at, _)| at as u64);
        Ok(reach - quietest * step - step / 2)
    }

    /// One part, as a complete WAV file of its own.
    pub fn read_part(&self, path: &Path, part: Part) -> Result<Vec<u8>, String> {
        let fault = file_fault::on_read(path);
        let mut file = fs::File::open(path).map_err(&fault)?;
        let (start, length) = (part.start * self.block(), part.length * self.block());
        let start = SeekFrom::Start(self.data_start + start);
        file.seek(start).map_err(&fault)?;
        let mut bytes = wav_header(length as u32, self.rate, self.channels, self.bits);
        file.take(length).read_to_end(&mut bytes).map_err(&fault)?;
        Ok(bytes)
    }

    /// When a part starts in the recording.
    pub fn seconds_at(&self, part: Part) -> u64 {
        (part.start * self.block() + self.byte_rate() / 2) / self.byte_rate()
    }
}

/// A stretch of a recording's sound, in whole frames from the start of the sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    start: u64,
    length: u64,
}

impl Part {
    pub fn frames(self) -> u64 {
        self.length
    }
}

/// Write the true lengths into a header that a recorder left wrong, only in the file that they
/// were measured from.
fn repair_header(path: &Path) -> Result<(), String> {
    wav::repair_lengths(path, |file| {
        let layout = Layout::of(file, path)?;
        let (start, length) = (layout.data_start, layout.data_length);
        let number = |length| u32::try_from(length).unwrap_or(u32::MAX);
        let lengths = wav::Lengths {
            riff: number(start - 8 + length),
            data_at: start - 4,
            data: number(length),
        };
        Ok(((), layout.header_wrong.then_some(lengths)))
    })
}

/// A recording file with no audio in it, as one check read it.
pub struct Empty {
    path: PathBuf,
    bytes: Vec<u8>,
}

impl Empty {
    /// A file with no byte at all, or a WAV with no whole frame. A file that does not parse is not
    /// empty.
    pub fn check(path: &Path) -> Option<Self> {
        let mut bytes = Vec::new();
        let file = fs::File::open(path).ok()?;
        file.take(HEAD + 1).read_to_end(&mut bytes).ok()?;
        let size = bytes.len() as u64;
        let empty = size <= HEAD
            && (size == 0
                || Layout::parse(&bytes, size).is_ok_and(|wav| wav.data_length < wav.block()));
        let path = path.to_owned();
        empty.then_some(Self { path, bytes })
    }

    /// Remove the file while it holds the bytes that the check read: audio that a sync put at the
    /// path since stays.
    pub fn remove(self) -> bool {
        use file_batch::{OwnFile, Written, remove_read};
        let removed = remove_read(&self.path, &self.bytes);
        matches!(
            removed.forget_own(OwnFile::EmptyRecording),
            Written::Done(())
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
