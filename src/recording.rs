//! Audio capture for a session. The host's own recorder writes 16 kHz mono PCM as a child process,
//! and stops if the app dies. Test builds start no process and touch no microphone.
use splat_campaign::file_batch::{self, Identity, wav};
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
const CUT_SEARCH_SECONDS: u64 = 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    PwRecord,
    Parecord,
    Arecord,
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

    /// A device can open and never supply samples, so this stops after three seconds.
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Probe {
    pub tool: Option<Tool>,
    pub inputs: Vec<Input>,
}

impl Probe {
    pub(crate) fn label_inputs(&mut self) {
        let all = self.inputs.clone();
        for input in &mut self.inputs {
            let same = |other: &&Input| other.description == input.description;
            if all.iter().filter(same).count() > 1 {
                input.description = format!("{} · {}", input.name, input.description);
            }
        }
    }
}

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

#[derive(Clone, Debug, PartialEq)]
pub enum Health {
    Starting,
    Hearing,
    Silent,
    Stalled,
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
    Done,
    #[cfg(any(test, feature = "test-support"))]
    Simulated,
    #[cfg(any(test, feature = "test-support"))]
    Delayed(mpsc::Receiver<()>),
}

pub const EXTENSIONS: &[&str] = &[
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

/// Only the private file reaches a recorder or the header repair. Its final name is a request.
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

pub struct Restart {
    pub tool: Tool,
    pub input: Option<String>,
}

pub struct Finished {
    pub path: PathBuf,
    pub restart: Option<Restart>,
}

pub struct Recorder {
    #[cfg(any(test, feature = "test-support"))]
    pub simulated_input: Option<String>,
    capture: Capture,
    file: RecordingFile,
    health: Health,
    size: u64,
    grew: Instant,
    heard: Instant,
    hearing: Option<f64>,
    checked: Instant,
}

/// Ask the child to finish its file if this process dies. It must not go on listening.
fn stop_with_parent(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: only async-signal-safe calls in the single thread between fork and exec.
    unsafe {
        command.pre_exec(|| {
            // A launcher can ignore or block SIGINT. Both settings survive exec.
            // The recorder needs SIGINT for Stop and when Splat exits.
            let mut stop = std::mem::MaybeUninit::uninit();
            if libc::signal(libc::SIGINT, libc::SIG_DFL) != libc::SIG_ERR
                && libc::sigemptyset(stop.as_mut_ptr()) == 0
                && libc::sigaddset(stop.as_mut_ptr(), libc::SIGINT) == 0
                && libc::sigprocmask(libc::SIG_UNBLOCK, stop.as_ptr(), std::ptr::null_mut()) == 0
                && libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGINT) == 0
            {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        });
    }
}

impl Recorder {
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

    pub fn destination(&self) -> &Path {
        &self.file.destination
    }

    pub fn seconds(&self) -> u64 {
        self.size.saturating_sub(WAV_HEADER) / BYTES_PER_SECOND
    }

    pub fn heard_just_now(&self) -> bool {
        self.hearing.is_some()
    }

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

    pub fn finishing(&self) -> bool {
        matches!(self.capture, Capture::Finishing { .. })
    }

    pub fn stalled(&self) -> bool {
        !self.finishing() && matches!(self.health, Health::Stalled | Health::Stopped(_))
    }

    pub fn restarting(&self) -> bool {
        matches!(&self.capture, Capture::Finishing { restart, .. } if restart.is_some())
    }

    pub fn restart_after_stop(&mut self, next: Option<Restart>) {
        if let Capture::Finishing { restart, .. } = &mut self.capture {
            *restart = next;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn delay_stop(&mut self) -> mpsc::Sender<()> {
        assert!(matches!(self.capture, Capture::Simulated));
        let (tx, rx) = mpsc::channel();
        self.capture = Capture::Delayed(rx);
        tx
    }

    /// A slow child keeps its live row: nothing can process or remove a file that it still writes.
    pub fn try_stop(&mut self) -> Option<Finished> {
        self.finish(false)
    }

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
            #[cfg(any(test, feature = "test-support"))]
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub data_start: u64,
    pub data_length: u64,
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub header_wrong: bool,
}

impl Layout {
    pub fn read(path: &Path) -> Result<Self, String> {
        let mut file = fs::File::open(path).map_err(file_fault::on_read(path))?;
        Self::of(&mut file, path)
    }

    fn of(file: &mut (impl Read + Seek), path: &Path) -> Result<Self, String> {
        let fault = file_fault::on_read(path);
        let size = file.seek(SeekFrom::End(0)).map_err(&fault)?;
        let mut read = |at: u64, length: u64| {
            let mut bytes = Vec::new();
            file.seek(SeekFrom::Start(at)).map_err(&fault)?;
            let part = file.by_ref().take(length);
            { part }.read_to_end(&mut bytes).map_err(&fault)?;
            Ok::<_, String>(bytes)
        };
        let number = |bytes: &[u8]| bytes.iter().rfold(0, |n, b| n << 8 | u64::from(*b));
        let head = read(0, 12)?;
        if head.len() < 12 {
            return Err("The recording is too short to read.".into());
        }
        if !head.starts_with(b"RIFF") || !head.ends_with(b"WAVE") {
            return Err("The recording is not a WAV file.".into());
        }
        let mut format = None;
        let mut at = 12;
        loop {
            let chunk = read(at, 8)?;
            if chunk.len() < 8 {
                break;
            }
            let (kind, length) = (&chunk[..4], number(&chunk[4..]));
            at += 8;
            if kind == b"fmt " {
                format = Some(read(at, 16)?);
            } else if kind == b"data" {
                let format = format.ok_or("The recording has no format before its sound.")?;
                let field = |at: usize, width| format.get(at..at + width).map_or(0, number);
                let (code, channels, rate, bits) =
                    (field(0, 2), field(2, 2), field(4, 4), field(14, 2));
                // 0xFFFE is the extensible form of the same PCM.
                if !matches!(code, 1 | 0xFFFE) || bits == 0 || channels == 0 || rate == 0 {
                    return Err("The recording is not plain PCM audio.".into());
                }
                let rest = size - at;
                let header_wrong = length == 0 || length > rest;
                return Ok(Self {
                    data_start: at,
                    data_length: if header_wrong { rest } else { length },
                    rate: rate as u32,
                    channels: channels as u16,
                    bits: bits as u16,
                    header_wrong,
                });
            }
            at += length.next_multiple_of(2);
        }
        Err("The recording has no sound in it.".into())
    }

    pub fn byte_rate(&self) -> u64 {
        u64::from(self.rate) * self.block()
    }

    pub fn seconds(&self) -> u64 {
        self.data_length / self.byte_rate()
    }

    fn block(&self) -> u64 {
        (u64::from(self.channels) * u64::from(self.bits / 8)).max(1)
    }

    /// Every number of `Part` and this one are in frames.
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
}

/// The worker plans the cuts and reads every part from one open recording.
/// A sync can replace or rewrite the WAV while the speech service is busy.
pub(crate) struct AudioSource {
    file: fs::File,
    path: PathBuf,
    identity: Identity,
    layout: Layout,
}

impl AudioSource {
    pub(crate) fn open(path: &Path, identity: Identity) -> Result<Self, String> {
        let mut file = fs::File::open(path).map_err(file_fault::on_read(path))?;
        let layout = Layout::of(&mut file, path)?;
        let source = Self {
            file,
            path: path.to_owned(),
            identity,
            layout,
        };
        source.check()?;
        Ok(source)
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        let now = Identity::of(&self.path).map_err(file_fault::on_read(&self.path))?;
        if now != self.identity {
            let name = file_fault::shown(&self.path);
            return Err(format!(
                "{name} changed on disk. Restore the matching recording before you continue."
            ));
        }
        Ok(())
    }

    /// A saved transcript counts these parts: the same file must always give the same ones.
    pub(crate) fn parts(&mut self, seconds: u64, max_bytes: u64) -> Result<Vec<Part>, String> {
        let layout = self.layout;
        let block = layout.block();
        let limit = (layout.byte_rate() * seconds).min(max_bytes.saturating_sub(WAV_HEADER));
        let limit = (limit / block).max(1);
        let mut parts = Vec::new();
        let mut start = 0;
        while start * block < layout.data_length {
            let last = layout.data_length - start * block <= limit * block;
            let length = if last {
                layout.data_length / block - start
            } else {
                limit - layout.quiet_offset(&mut self.file, &self.path, start, limit)?
            };
            parts.push(Part { start, length });
            if last {
                break;
            }
            start += length;
        }
        Ok(parts)
    }

    pub(crate) fn read_part(&mut self, part: Part) -> Result<Vec<u8>, String> {
        self.check()?;
        let fault = file_fault::on_read(&self.path);
        let layout = self.layout;
        let start = layout.data_start + part.start * layout.block();
        let length = part.length * layout.block();
        self.file.seek(SeekFrom::Start(start)).map_err(&fault)?;
        let mut bytes = wav_header(length as u32, layout.rate, layout.channels, layout.bits);
        let header = bytes.len();
        bytes.resize(header + length as usize, 0);
        self.file.read_exact(&mut bytes[header..]).map_err(&fault)?;
        Ok(bytes)
    }

    pub(crate) fn seconds_at(&self, part: Part) -> u64 {
        let layout = self.layout;
        (part.start * layout.block() + layout.byte_rate() / 2) / layout.byte_rate()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    start: u64,
    length: u64,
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

pub struct Empty {
    path: PathBuf,
    bytes: Vec<u8>,
}

impl Empty {
    /// A file that does not parse is not empty.
    pub fn check(path: &Path) -> Option<Self> {
        const LARGEST: u64 = 64 * 1024;
        let mut bytes = Vec::new();
        let file = fs::File::open(path).ok()?;
        file.take(LARGEST + 1).read_to_end(&mut bytes).ok()?;
        let layout = Layout::of(&mut io::Cursor::new(&bytes), path);
        let silent = layout.is_ok_and(|wav| wav.data_length < wav.block());
        let empty = bytes.is_empty() || silent && bytes.len() as u64 <= LARGEST;
        let path = path.to_owned();
        empty.then_some(Self { path, bytes })
    }

    /// Remove the file while it holds the bytes that the check read: audio that a sync put at the
    /// path since stays.
    pub fn remove(self) -> bool {
        file_batch::remove_read(&self.path, &self.bytes).is_ok()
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
    fn a_recorder_is_asked_for_one_kind_of_audio_and_never_hears_the_computer() {
        let text = "Source #54\n\tName: out.monitor\n\tDescription: Monitor of Speakers\nSource #55\n\tName: in.analog\n\tDescription: Built-in Audio\nSource #60\n\tName: usb\n";
        let found = parse_sources(text);
        let found: Vec<_> = found.iter().map(|i| (&*i.name, &*i.description)).collect();
        assert_eq!(found, [("in.analog", "Built-in Audio"), ("usb", "usb")]);
        let said = |tool: Tool, path: Option<&str>| {
            let input = tool.can_choose_input().then_some("usb");
            let command = tool.capture_command(input, path.map(Path::new));
            let args: Vec<_> = command
                .get_args()
                .map(|arg| arg.to_string_lossy())
                .collect();
            args.join(" ")
        };
        let pw = "--rate 16000 --channels 1 --format s16 --target usb --properties { node.dont-fallback = true }";
        let pa = "--rate=16000 --channels=1 --format=s16le";
        let wav = |tool| said(tool, Some("a.wav"));
        assert_eq!(wav(Tool::PwRecord), format!("{pw} a.wav"));
        assert_eq!(said(Tool::PwRecord, None), format!("{pw} --raw -"));
        assert_eq!(
            wav(Tool::Parecord),
            format!("{pa} --file-format=wav --device=usb a.wav")
        );
        assert_eq!(
            said(Tool::Parecord, None),
            format!("{pa} --raw --device=usb")
        );
        assert_eq!(
            wav(Tool::Arecord),
            "-q -f S16_LE -r 16000 -c 1 -t wav a.wav"
        );
        assert_eq!(
            said(Tool::Arecord, None),
            "-q -f S16_LE -r 16000 -c 1 -t raw"
        );
    }

    #[test]
    fn sound_is_found_and_repaired_and_only_an_empty_file_goes() {
        let dir = tempfile::tempdir().unwrap();
        let good = wav_bytes(&[5; 100]);
        // A chunk of odd length before the data is padded.
        let extra = [&good[..36], b"LIST\x03\0\0\0abc\0", &good[36..]].concat();
        let layout = Layout::read(&write(dir.path(), "extra.wav", &extra)).unwrap();
        assert_eq!((layout.data_start, layout.data_length), (56, 200));
        // Another program can write a long comment before the sound.
        let comment = [&b"LIST"[..], &70_000_u32.to_le_bytes(), &[0; 70_000]].concat();
        let long = [&good[..36], &comment, &good[36..]].concat();
        let layout = Layout::read(&write(dir.path(), "long.wav", &long)).unwrap();
        assert_eq!((layout.data_start, layout.data_length), (70_052, 200));
        let mut crashed = good.clone();
        crashed[40..44].fill(0);
        crashed[4..8].fill(0);
        let path = write(dir.path(), "crash.wav", &crashed);
        assert_eq!(Layout::read(&path).unwrap().data_length, 200);
        repair_header(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), good);
        let mut float = good.clone();
        float[20] = 3;
        for (bytes, words) in [
            (&b"RIFF"[..], "too short"),
            (b"not a wave file at all", "not a WAV"),
            (b"RIFF\0\0\0\0WAVEjunk\0\0\0\0", "no sound"),
            (&float, ""),
        ] {
            let path = write(dir.path(), "bad.wav", bytes);
            assert!(Layout::read(&path).unwrap_err().contains(words), "{words}");
            assert!(
                Empty::check(&path).is_none(),
                "words that do not parse stay"
            );
        }
        assert!(Empty::check(&path).is_none());
        assert!(Empty::check(&write(dir.path(), "none.wav", &[])).is_some());
        let path = write(dir.path(), "night.wav", &wav_bytes(&[]));
        let empty = || Empty::check(&path).expect("a header with no audio");
        let old = empty();
        fs::write(&path, &good).unwrap();
        assert!(!old.remove(), "a sync brought audio after the check");
        assert_eq!(fs::read(&path).unwrap(), good);
        fs::write(&path, wav_bytes(&[])).unwrap();
        assert!(empty().remove() && !path.exists());

        let mut samples = vec![3; 40_000];
        let peak = |samples: &[i16]| {
            let bytes = wav_bytes(samples);
            last_second_peak(&write(dir.path(), "p.wav", &bytes), bytes.len() as u64)
        };
        assert_eq!(peak(&samples), Some(3));
        samples[39_000] = -9000;
        assert_eq!(peak(&samples), Some(9000));
    }

    /// A 16-bit file with `channels` in its header.
    fn wide(channels: u16, payload: &[u8]) -> Vec<u8> {
        let mut wav = wav_bytes(&[]);
        wav[4..8].copy_from_slice(&(payload.len() as u32 + 36).to_le_bytes());
        wav[22..24].copy_from_slice(&channels.to_le_bytes());
        wav[28..32].copy_from_slice(&(32_000 * u32::from(channels)).to_le_bytes());
        wav[32..34].copy_from_slice(&(2 * channels).to_le_bytes());
        wav[40..44].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        wav.extend(payload);
        wav
    }

    #[test]
    fn parts_keep_every_frame_within_both_limits_and_repeat_exactly() {
        let dir = tempfile::tempdir().unwrap();
        for (channels, byte_frames) in [(1, 12_000), (1, 48_000), (2, 8_000), (2, 24_000)] {
            let frame = usize::from(channels) * 2;
            let limit = 16_000.min(byte_frames);
            let max_bytes = (44 + byte_frames * frame) as u64;
            for (frames, tail) in [
                (limit - 1, 0),
                (limit, 0),
                (limit + 1, 0),
                (limit, frame - 1),
            ] {
                let bytes = 0..frames * frame + tail;
                let payload: Vec<u8> = bytes.map(|at| (at * 29 + at / 251) as u8).collect();
                let path = write(dir.path(), "sound.wav", &wide(channels, &payload));
                let mut source = AudioSource::open(&path, Identity::of(&path).unwrap()).unwrap();
                let parts = source.parts(1, max_bytes).unwrap();
                assert_eq!(parts, source.parts(1, max_bytes).unwrap());
                // A saved transcript counts the piece of a frame past the limit as a part.
                assert_eq!(parts.len() > 1, frames > limit || tail > 0);
                let mut joined = Vec::new();
                for &part in &parts {
                    let clip = source.read_part(part).unwrap();
                    assert!(part.length <= limit as u64 && clip.len() as u64 <= max_bytes);
                    assert_eq!(clip, wide(channels, &clip[44..]));
                    joined.extend_from_slice(&clip[44..]);
                }
                assert_eq!(joined, payload[..frames * frame]);
            }
        }
        // A cut goes to a pause, and silence costs no length.
        let mut samples = vec![4000_i16; 16_000 * 90];
        samples[16_000 * 50..16_000 * 51].fill(0);
        let silence = vec![0; 16_000 * 90];
        for (samples, seconds) in [(samples, 50..51), (silence, 59..61)] {
            let path = write(dir.path(), "talk.wav", &wav_bytes(&samples));
            let mut source = AudioSource::open(&path, Identity::of(&path).unwrap()).unwrap();
            let parts = source.parts(60, 24_000_000).unwrap();
            assert!(seconds.contains(&(parts[0].length / 16_000)));
        }
    }

    /// A script in place of the recorder: `$OUT` is the private file.
    fn script(dir: &Path, body: &str) -> Recorder {
        use std::os::unix::process::CommandExt;
        let file = RecordingFile::new(dir.join("out.wav")).unwrap();
        let path = write(dir, "recorder.sh", body.as_bytes());
        let mut command = Command::new("sh");
        command.arg(path).env("OUT", &*file.private);
        // Model a launch with SIGINT blocked and ignored before the recorder prepares the child.
        // SAFETY: only async-signal-safe calls in the child. The test process keeps its signals.
        unsafe {
            command.pre_exec(|| {
                let mut blocked = std::mem::MaybeUninit::uninit();
                if libc::sigemptyset(blocked.as_mut_ptr()) == 0
                    && libc::sigaddset(blocked.as_mut_ptr(), libc::SIGINT) == 0
                    && libc::sigprocmask(libc::SIG_BLOCK, blocked.as_ptr(), std::ptr::null_mut())
                        == 0
                    && libc::signal(libc::SIGINT, libc::SIG_IGN) != libc::SIG_ERR
                {
                    Ok(())
                } else {
                    Err(io::Error::last_os_error())
                }
            });
        }
        Recorder::spawn(command, file).unwrap()
    }

    fn check(recorder: &mut Recorder) -> &Health {
        recorder.checked = Instant::now() - CHECK_EVERY;
        recorder.poll();
        recorder.health()
    }

    #[test]
    fn the_recorder_finishes_its_file_and_a_fault_is_said() {
        fn wait_for(mut ready: impl FnMut() -> bool) {
            let start = Instant::now();
            while !ready() {
                assert!(start.elapsed() < STOP_WAIT, "the recorder did not respond");
                std::thread::yield_now();
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let sound = wav_bytes(&[7; 4]);
        let whole = write(dir.path(), "whole", &sound);
        let ready = dir.path().join("ready");
        let body = format!(
            "trap 'cp \"{}\" \"$OUT\"; exit 0' INT\n: >'{}'\nwhile :; do sleep 0.02; done",
            whole.display(),
            ready.display()
        );
        for stop in [true, false] {
            let recorder = script(dir.path(), &body);
            let path = recorder.destination().to_owned();
            wait_for(|| ready.exists());
            fs::remove_file(&ready).unwrap();
            if stop {
                assert_eq!(recorder.stop(), path);
            } else {
                drop(recorder);
            }
            assert_eq!(fs::read(&path).unwrap(), sound);
        }
        let mut gone = script(dir.path(), "echo 'no such device' >&2\nexit 3");
        wait_for(|| check(&mut gone) != &Health::Starting);
        assert_eq!(gone.health(), &Health::Stopped("no such device".into()));

        let mut quiet = script(dir.path(), "exec sleep 30");
        fs::write(&quiet.file.private, wav_bytes(&[3; 100])).unwrap();
        assert_eq!(check(&mut quiet), &Health::Starting);
        (quiet.size, quiet.heard) = (0, Instant::now() - SILENT_AFTER);
        assert_eq!(check(&mut quiet), &Health::Silent);
        quiet.grew = Instant::now() - STALLED_AFTER;
        assert_eq!(check(&mut quiet), &Health::Stalled);
        crate::frame_clock::set(10.0);
        quiet.simulate_health(Health::Hearing);
        crate::frame_clock::set(14.5);
        assert_eq!(quiet.expire(), Some(Duration::from_millis(500)));
        crate::frame_clock::set(15.0);
        assert!(quiet.expire().is_none() && !quiet.heard_just_now());
    }

    #[test]
    fn a_recording_never_takes_the_name_of_another_file() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join("nested").join(name);
        let start = |path| Recorder::start(Tool::Simulated, None, path).unwrap();
        assert_eq!(start(at("a.wav")).stop(), at("a.wav"));
        assert_eq!(Layout::read(&at("a.wav")).unwrap().seconds(), 1);
        // A sync takes the name while the microphone is open.
        let recorder = start(at("b.wav"));
        fs::write(at("b.wav"), "Synced.").unwrap();
        fs::write(at("b (2).summary.md"), "Another recording's.").unwrap();
        assert_eq!(recorder.stop(), at("b (3).wav"));
        assert_eq!(fs::read(at("b.wav")).unwrap(), b"Synced.");
        assert_eq!(start(at("b.wav")).destination(), at("b (4).wav"));
        let (new, old) = (fs::read(at("b (3).wav")), fs::read(at("a.wav")));
        assert_eq!(new.unwrap(), old.unwrap());
    }
}
