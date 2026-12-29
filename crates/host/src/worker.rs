//! A run mode in a process of its own: a process holds one build of ONNX
//! Runtime, and a graphics driver that crashes or hangs takes only that
//! process with it.
//!
//! The parent sends `SPEAK`; for each `AUDIO` the worker answers with, the
//! parent says `GO` or `STOP`, so stopping costs what it costs in-process. A
//! sentence ends with `DONE` or `FAILED`. While waiting, the parent asks its
//! caller with empty audio whether to go on; told to stop, it returns at once
//! and clears the rest away before the next sentence. Frames on the child's stdin and
//! stdout: a kind byte, a little-endian `u32` length, then that many bytes.

use std::io::{self, Read, Write};
use std::os::windows::{io::AsRawHandle, process::CommandExt};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, bail};
use bluetts_voices::Voice;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};

use crate::align::Spoken;
use crate::modes::{self, Mode};
use crate::speak::Synth;

/// The command line that makes the helper a worker: `--worker <mode id>`.
pub const ARG: &str = "--worker";

const SPEAK: u8 = 1;
const GO: u8 = 2;
const STOP: u8 = 3;
const READY: u8 = 4;
const AUDIO: u8 = 5;
const DONE: u8 = 6;
const FAILED: u8 = 7;

/// More than a minute of audio; anything longer is not a frame.
const LARGEST: u32 = 16 << 20;
/// How long loading the models may take, and a piece of a sentence.
/// Short enough that the CPU can still speak before a program gives up.
pub const LOADING: Duration = Duration::from_secs(40);
const SPEAKING: Duration = Duration::from_secs(30);

/// [`LOADING`], but longer for OpenVINO: the first time, Intel's compiler takes
/// close to a minute on the graphics. It is kept by the driver after that.
pub fn loading(mode: &Mode) -> Duration {
    match mode {
        Mode::OpenVino => Duration::from_secs(150),
        _ => LOADING,
    }
}
/// How often the caller is asked whether to go on.
const ASKING: Duration = Duration::from_millis(100);

#[derive(Serialize, Deserialize)]
struct Speak {
    text: String,
    lang: String,
    voice: Voice,
    speed: f64,
}

fn write(out: &mut impl Write, kind: u8, payload: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(payload.len() + 5);
    frame.push(kind);
    frame.extend((payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(payload);
    out.write_all(&frame)?;
    out.flush()
}

fn read(input: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut header = [0u8; 5];
    input.read_exact(&mut header)?;
    let length = u32::from_le_bytes([header[1], header[2], header[3], header[4]]);
    if length > LARGEST {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not a frame"));
    }
    let mut payload = vec![0; length as usize];
    input.read_exact(&mut payload)?;
    Ok((header[0], payload))
}

/// The worker's side: loads `synth`, then speaks what it is asked until the
/// parent closes the pipe.
pub fn serve(mut input: impl Read, mut output: impl Write, synth: &mut dyn Synth) -> io::Result<()> {
    if let Err(e) = synth.ready() {
        return write(&mut output, FAILED, format!("{e:#}").as_bytes());
    }
    write(&mut output, READY, &[])?;
    loop {
        let (kind, payload) = match read(&mut input) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            frame => frame?,
        };
        if kind != SPEAK {
            continue;
        }
        let ask: Speak = serde_json::from_slice(&payload)?;
        let mut stopped = false;
        let result = synth.synth(&ask.text, &ask.lang, &ask.voice, ask.speed, &mut |audio| {
            let bytes: Vec<u8> = audio.iter().flat_map(|s| s.to_le_bytes()).collect();
            write(&mut output, AUDIO, &bytes)?;
            stopped = read(&mut input)?.0 != GO;
            anyhow::ensure!(!stopped, "cancelled");
            Ok(())
        });
        match result {
            Err(e) if !stopped => write(&mut output, FAILED, format!("{e:#}").as_bytes())?,
            _ => {
                let words: Vec<(usize, u32)> = synth.spoken().iter().map(|w| (w.start, w.letters)).collect();
                write(&mut output, DONE, &serde_json::to_vec(&words)?)?;
            }
        }
    }
}

/// The parent's side: a [`Synth`] that speaks in a worker.
pub struct WorkerSynth {
    to_worker: Box<dyn Write + Send>,
    from_worker: mpsc::Receiver<io::Result<(u8, Vec<u8>)>>,
    child: Option<Child>,
    patience: Duration,
    spoken: Vec<Spoken>,
    /// Why the worker is no longer used.
    lost: Option<String>,
    /// A sentence was stopped before the worker finished it: when it stopped.
    unfinished: Option<Instant>,
}

impl WorkerSynth {
    /// Starts `helper` as a worker for `mode` and waits for its models.
    pub fn spawn(helper: &Path, mode: &Mode) -> anyhow::Result<Self> {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = Command::new(helper);
        command.args([ARG, &mode.id()]).creation_flags(CREATE_NO_WINDOW);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
        // The DLLs that a runtime of its own needs beside ONNX Runtime.
        let needs = match mode {
            Mode::Cuda => Some(modes::cudnn()),
            Mode::OpenVino => Some(helper.parent().map(|dir| dir.join(r"runtimes\openvino"))),
            _ => None,
        };
        if let Some(first) = needs {
            let path = modes::search_path(
                bluetts_protocol::is_elevated(),
                &std::env::var_os("PATH").unwrap_or_default(),
                &modes::machine_path(),
                first.as_deref(),
            );
            command.env("PATH", std::env::join_paths(path)?);
        }
        let mut child = command.spawn().context("start the worker")?;
        die_with_us(&child);
        let pipes = child.stdout.take().zip(child.stdin.take());
        let (from_worker, to_worker) = pipes.context("the worker has no pipes")?;
        Self::start(from_worker, to_worker, Some(child), loading(mode), SPEAKING)
    }

    /// Talks to a worker over `input` and `output`.
    pub fn over(
        input: impl Read + Send + 'static,
        output: impl Write + Send + 'static,
        patience: Duration,
    ) -> anyhow::Result<Self> {
        Self::start(input, output, None, patience, patience)
    }

    fn start(
        mut input: impl Read + Send + 'static,
        output: impl Write + Send + 'static,
        child: Option<Child>,
        loading: Duration,
        patience: Duration,
    ) -> anyhow::Result<Self> {
        // Reading on a thread is what lets waiting for an answer end.
        let (sender, from_worker) = mpsc::channel();
        thread::spawn(move || {
            loop {
                let frame = read(&mut input);
                let last = frame.is_err();
                if sender.send(frame).is_err() || last {
                    break;
                }
            }
        });
        let mut worker = Self {
            to_worker: Box::new(output),
            from_worker,
            child,
            patience: loading,
            spoken: Vec::new(),
            lost: None,
            unfinished: None,
        };
        match worker.receive()? {
            (READY, _) => {}
            (FAILED, why) => bail!("{}", String::from_utf8_lossy(&why)),
            _ => bail!("the worker answered out of turn"),
        }
        worker.patience = patience;
        Ok(worker)
    }

    fn receive(&mut self) -> anyhow::Result<(u8, Vec<u8>)> {
        self.within(self.patience)
    }

    fn within(&mut self, patience: Duration) -> anyhow::Result<(u8, Vec<u8>)> {
        match self.from_worker.recv_timeout(patience) {
            Ok(Ok(frame)) => Ok(frame),
            Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Disconnected) => Err(self.give_up("the worker stopped")),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(self.give_up("the worker did not answer")),
        }
    }

    /// The next frame of a sentence, asking meanwhile whether to go on.
    fn receive_while(
        &mut self,
        on_chunk: &mut dyn FnMut(&[f32]) -> anyhow::Result<()>,
    ) -> anyhow::Result<(u8, Vec<u8>)> {
        let asked = Instant::now();
        loop {
            match self.from_worker.recv_timeout(ASKING.min(self.patience)) {
                Ok(Ok(frame)) => return Ok(frame),
                Err(mpsc::RecvTimeoutError::Timeout) if asked.elapsed() < self.patience => {
                    if let Err(stop) = on_chunk(&[]) {
                        self.unfinished = Some(asked);
                        return Err(stop);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => return Err(self.give_up("the worker did not answer")),
                _ => return Err(self.give_up("the worker stopped")),
            }
        }
    }

    /// Stops and discards a sentence left unfinished. The time it has already
    /// taken counts against the worker.
    fn clear(&mut self) -> anyhow::Result<()> {
        let Some(since) = self.unfinished.take() else { return Ok(()) };
        loop {
            match self.within(self.patience.saturating_sub(since.elapsed()).max(ASKING))? {
                (AUDIO, _) => self.send(STOP, &[])?,
                (DONE | FAILED, _) => return Ok(()),
                _ => return Err(self.give_up("the worker answered out of turn")),
            }
        }
    }

    fn send(&mut self, kind: u8, payload: &[u8]) -> anyhow::Result<()> {
        write(&mut self.to_worker, kind, payload).map_err(|_| self.give_up("the worker stopped"))
    }

    fn give_up(&mut self, why: &str) -> anyhow::Error {
        self.lost = Some(why.into());
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        anyhow!(why.to_owned())
    }
}

impl Drop for WorkerSynth {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Synth for WorkerSynth {
    fn ready(&mut self) -> anyhow::Result<()> {
        match &self.lost {
            Some(why) => Err(anyhow!(why.clone())),
            None => Ok(()),
        }
    }

    fn spoken(&mut self) -> Vec<Spoken> {
        self.spoken.clone()
    }

    fn synth(
        &mut self,
        text: &str,
        lang: &str,
        voice: &Voice,
        speed: f64,
        on_chunk: &mut dyn FnMut(&[f32]) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        self.ready()?;
        self.clear()?;
        self.spoken.clear();
        let ask = Speak { text: text.into(), lang: lang.into(), voice: voice.clone(), speed };
        self.send(SPEAK, &serde_json::to_vec(&ask)?)?;
        let mut stopped = None;
        loop {
            let frame = match stopped {
                None => self.receive_while(on_chunk)?,
                Some(_) => self.receive()?,
            };
            match frame {
                (AUDIO, bytes) => {
                    let audio: Vec<f32> =
                        bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
                    stopped = on_chunk(&audio).err();
                    self.send(if stopped.is_some() { STOP } else { GO }, &[])?;
                }
                (DONE, words) => {
                    if let Some(e) = stopped {
                        return Err(e);
                    }
                    let words: Vec<(usize, u32)> = serde_json::from_slice(&words)?;
                    self.spoken = words.into_iter().map(|(start, letters)| Spoken { start, letters }).collect();
                    return Ok(());
                }
                (FAILED, why) => bail!("{}", String::from_utf8_lossy(&why)),
                _ => return Err(self.give_up("the worker answered out of turn")),
            }
        }
    }
}

/// Puts the child in a job that Windows ends when this process does, however
/// that happens.
fn die_with_us(child: &Child) {
    static JOB: OnceLock<Option<isize>> = OnceLock::new();
    let job = JOB.get_or_init(|| {
        // SAFETY: plain Win32 calls; the handle is kept open for the life of the process.
        unsafe {
            let job = CreateJobObjectW(None, None).ok()?;
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            )
            .ok()?;
            Some(job.0 as isize)
        }
    });
    if let Some(job) = *job {
        // SAFETY: both handles are open.
        let assigned = unsafe {
            AssignProcessToJobObject(HANDLE(job as *mut _), HANDLE(child.as_raw_handle()))
        };
        if let Err(e) = assigned {
            eprintln!("the worker is not tied to the helper: {e}");
        }
    }
}
