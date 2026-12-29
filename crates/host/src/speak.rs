//! Turns one request into audio and events.

use std::time::SystemTime;
use std::{
    collections::{BTreeMap, HashMap},
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, PoisonError},
};

use anyhow::{Context, anyhow};
use blue_rs::{
    BlueTts, PrecisionSetting, Provider, SynthesisOptions, VoiceStyle,
    gpu_flow::{GpuOptions, Isolation},
    gpu_verdict::VerdictFile,
    phonemize::{Language, Phonemizer},
};
use bluetts_protocol::{Fragment, Reply, SpeakRequest};
use bluetts_voices::Voice;

use crate::align::{self, Spoken};
use crate::modes::Mode;
use crate::text::{self, Sentence};

const RATE: u64 = 44_100;
/// Audio goes out in tenths of a second, so an abort is noticed quickly.
const AUDIO_PIECE: usize = 8_820;

pub trait Synth: Send {
    /// Loads whatever is needed. An error here fails every sentence.
    fn ready(&mut self) -> anyhow::Result<()> {
        Ok(())
    }

    /// The words of the last `synth`, where the engine can tell.
    fn spoken(&mut self) -> Vec<Spoken> {
        Vec::new()
    }

    fn synth(
        &mut self,
        text: &str,
        lang: &str,
        voice: &Voice,
        speed: f64,
        on_chunk: &mut dyn FnMut(&[f32]) -> anyhow::Result<()>,
    ) -> anyhow::Result<()>;
}

/// How the model author's engine is opened. Nothing comes from the
/// environment, and no failed card is remembered between runs: the helper's own
/// worker process and router already see to a driver that fails.
pub fn gpu_options(mode: &Mode) -> GpuOptions {
    GpuOptions {
        wanted: *mode == Mode::GpuEngine,
        isolation: Isolation::InProcess,
        worker: None,
        verdicts: VerdictFile::disabled(),
        fault: None,
        ..GpuOptions::from_env()
    }
}

/// The author's engine goes on on the CPU when its card fails; that is not the
/// mode the user chose.
pub fn still_on_card(mode: &Mode, adapter: Option<&str>) -> anyhow::Result<()> {
    anyhow::ensure!(*mode != Mode::GpuEngine || adapter.is_some(), "the graphics card stopped answering");
    Ok(())
}

/// The BlueV3 models, in one of the run modes.
pub struct BlueSynth {
    tts: BlueTts,
    mode: Mode,
    phonemizer: Phonemizer,
    models: PathBuf,
    /// Voices already read, with the time their file had then.
    styles: HashMap<PathBuf, (Option<SystemTime>, VoiceStyle)>,
    said: Vec<Spoken>,
}

impl BlueSynth {
    pub fn load(models: &Path) -> anyhow::Result<Self> {
        Self::load_mode(models, &Mode::CpuInt8)
    }

    /// Fails if this computer cannot run the mode; it never runs another one
    /// quietly instead.
    pub fn load_mode(models: &Path, mode: &Mode) -> anyhow::Result<Self> {
        crate::init_ort_for(mode)?;
        let precision = match mode {
            Mode::CpuInt8 => PrecisionSetting::Int8,
            _ => PrecisionSetting::Fp32,
        };
        let provider = match *mode {
            Mode::DirectMl(card) => Provider::DirectMl(card),
            Mode::Cuda => Provider::Cuda,
            Mode::OpenVino => Provider::OpenVino,
            _ => Provider::Cpu,
        };
        let mut tts = BlueTts::from_dir_on(models, precision, provider, gpu_options(mode)).context("load model")?;
        if *mode == Mode::GpuEngine {
            tts.wait_for_gpu();
            still_on_card(mode, tts.gpu_adapter()).context("the graphics engine did not start on this computer")?;
        }
        Ok(Self {
            tts,
            mode: *mode,
            phonemizer: Phonemizer::open(
                Some(models.join("renikud-plus.onnx")),
                Some(models.join("polyg2p")),
                Language::Hebrew,
            )
            .context("load front end")?,
            models: models.to_path_buf(),
            styles: HashMap::new(),
            said: Vec::new(),
        })
    }
}

impl Synth for BlueSynth {
    fn spoken(&mut self) -> Vec<Spoken> {
        std::mem::take(&mut self.said)
    }

    fn synth(
        &mut self,
        text: &str,
        lang: &str,
        voice: &Voice,
        speed: f64,
        on_chunk: &mut dyn FnMut(&[f32]) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        // A built-in voice ships with the models; a cloned one is the user's.
        let mut path = self.models.join("voices").join(&voice.file);
        if !path.is_file() {
            path = bluetts_voices::home().join("voices").join(&voice.file);
        }
        // A deleted voice's id, and so its file name, can be used again.
        let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if self.styles.get(&path).is_none_or(|(read, _)| *read != changed) {
            self.styles.insert(path.clone(), (changed, VoiceStyle::from_json(&path)?));
        }
        let options = SynthesisOptions {
            lang: Language::try_from(lang)?.code().to_owned(),
            speed,
            ..Default::default()
        };
        let mut before = 0;
        let said = &mut self.said;
        said.clear();
        self.tts.synthesize_text_streaming_with_info(
            &mut self.phonemizer,
            text,
            &self.styles[&path].1,
            options,
            |piece, info| {
                // The piece starts with the silence that joins it to the last.
                let offset = before + piece.len().saturating_sub(info.samples);
                before += piece.len();
                if let Some(a) = &info.alignment {
                    let per_frame = info.samples as f64 / a.frames.max(1) as f64;
                    said.extend(align::spoken_words(
                        &a.weights, a.frames, a.symbols, &a.words, per_frame, offset,
                    ));
                }
                on_chunk(piece)
            },
        )?;
        still_on_card(&self.mode, self.tts.gpu_adapter())
    }
}

type Loader = Box<dyn FnMut() -> anyhow::Result<Box<dyn Synth>> + Send>;

/// A synthesizer loaded when first needed. A failed load is tried again on the
/// next sentence, so models downloaded meanwhile are picked up.
pub struct LazySynth {
    load: Loader,
    loaded: Option<Box<dyn Synth>>,
}

impl LazySynth {
    pub fn new(load: impl FnMut() -> anyhow::Result<Box<dyn Synth>> + Send + 'static) -> Self {
        Self { load: Box::new(load), loaded: None }
    }

    pub fn load(&mut self) -> anyhow::Result<&mut Box<dyn Synth>> {
        if self.loaded.is_none() {
            self.loaded = Some((self.load)()?);
        }
        self.loaded.as_mut().context("not loaded")
    }
}

impl Synth for LazySynth {
    fn spoken(&mut self) -> Vec<Spoken> {
        self.loaded.as_mut().map(|synth| synth.spoken()).unwrap_or_default()
    }

    fn ready(&mut self) -> anyhow::Result<()> {
        self.load().map(|_| ())
    }

    fn synth(
        &mut self,
        text: &str,
        lang: &str,
        voice: &Voice,
        speed: f64,
        on_chunk: &mut dyn FnMut(&[f32]) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        self.load()?.synth(text, lang, voice, speed, on_chunk)
    }
}

/// First come, first served for one engine. A plain mutex lets the thread that
/// just released it take it again, so one program could starve another.
struct Turn(usize);

/// Per engine: the next ticket, and the ticket being served.
static QUEUES: Mutex<BTreeMap<usize, (u64, u64)>> = Mutex::new(BTreeMap::new());
static TURNS: Condvar = Condvar::new();

impl Turn {
    fn take(engine: usize) -> Self {
        let mut queues = QUEUES.lock().unwrap_or_else(PoisonError::into_inner);
        let queue = queues.entry(engine).or_default();
        let ticket = queue.0;
        queue.0 += 1;
        while queues.get(&engine).is_some_and(|q| q.1 != ticket) {
            queues = TURNS.wait(queues).unwrap_or_else(PoisonError::into_inner);
        }
        Turn(engine)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut queues = QUEUES.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(queue) = queues.get_mut(&self.0) {
            queue.1 += 1;
        }
        TURNS.notify_all();
    }
}

struct Writer<'a> {
    out: &'a mut dyn FnMut(Reply) -> io::Result<()>,
    bytes: u64,
}

impl Writer<'_> {
    fn audio(&mut self, pcm: &[u8]) -> io::Result<()> {
        for piece in pcm.chunks(AUDIO_PIECE) {
            (self.out)(Reply::Audio(piece.to_vec()))?;
            self.bytes += piece.len() as u64;
        }
        Ok(())
    }
}

enum Outcome {
    Audio(Vec<f32>, Vec<Spoken>),
    /// The program stopped listening.
    Gone,
    /// The engine cannot speak at all.
    Unready(anyhow::Error),
    /// This sentence cannot be spoken.
    Failed(anyhow::Error),
}

fn synthesize(
    synth: &Mutex<dyn Synth>,
    voice: &Voice,
    sentence: &Sentence,
    speed: f64,
    listening: &dyn Fn() -> bool,
) -> Outcome {
    // One sentence per turn: programs speaking at once alternate.
    let _turn = Turn::take(std::ptr::from_ref(synth).cast::<u8>() as usize);
    let mut synth = synth.lock().unwrap_or_else(PoisonError::into_inner);
    let mut audio = Vec::new();
    let mut gone = false;
    let result = catch_unwind(AssertUnwindSafe(|| {
        if let Err(e) = synth.ready() {
            return Err(Outcome::Unready(e));
        }
        synth
            .synth(&sentence.text, sentence.lang, voice, speed, &mut |chunk| {
                audio.extend_from_slice(chunk);
                gone = !listening();
                anyhow::ensure!(!gone, "cancelled");
                Ok(())
            })
            .map_err(Outcome::Failed)
    }));
    match result {
        _ if gone => Outcome::Gone,
        Ok(Ok(())) => Outcome::Audio(audio, synth.spoken()),
        Ok(Err(outcome)) => outcome,
        Err(_) => Outcome::Failed(anyhow!("the speech engine crashed on this sentence")),
    }
}

/// Sends a request's audio and events to `out`, ending with `Done` or `Error`.
/// Fails only when the program has stopped listening: `out` failed, or
/// `listening` said so between two chunks of a sentence.
pub fn speak(
    synth: &Mutex<dyn Synth>,
    voice: &Voice,
    req: &SpeakRequest,
    listening: &dyn Fn() -> bool,
    out: &mut dyn FnMut(Reply) -> io::Result<()>,
) -> io::Result<()> {
    let mut writer = Writer { out, bytes: 0 };
    let mut spoken = 0;
    let mut failure = None;
    for fragment in &req.fragments {
        match fragment {
            Fragment::Bookmark { name } => {
                (writer.out)(Reply::Bookmark { name: name.clone(), byte_offset: writer.bytes })?;
            }
            Fragment::Silence { ms } => {
                let samples = u64::from((*ms).min(60_000)) * RATE / 1000;
                writer.audio(&vec![0; 2 * samples as usize])?;
            }
            Fragment::Text { text, src_offset, lang_id, rate, volume } => {
                let speed = text::speed(voice.speed, req.rate.saturating_add(*rate));
                let gain = (req.volume.min(100) * (*volume).min(100)) as f32 / 10_000.0;
                for sentence in text::sentences(text, *src_offset, *lang_id, &voice.latin_lang) {
                    let (audio, said) = match synthesize(synth, voice, &sentence, speed, listening) {
                        Outcome::Audio(audio, said) => (audio, said),
                        Outcome::Gone => return Err(io::ErrorKind::BrokenPipe.into()),
                        Outcome::Unready(e) => return report(&mut writer, &e),
                        // A line the engine cannot read must not end the reading.
                        Outcome::Failed(e) => {
                            eprintln!("skipped a sentence: {e:#}");
                            failure = Some(e);
                            continue;
                        }
                    };
                    spoken += 1;
                    let starts = text::word_starts(&sentence.words, &said, audio.len());
                    for (word, start) in sentence.words.iter().zip(starts) {
                        (writer.out)(Reply::Word {
                            src_offset: word.src_offset,
                            len: word.len,
                            byte_offset: writer.bytes + 2 * start as u64,
                        })?;
                    }
                    let pcm: Vec<u8> = audio
                        .iter()
                        .flat_map(|s| (((s * gain).clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
                        .collect();
                    writer.audio(&pcm)?;
                }
            }
        }
    }
    match failure {
        Some(e) if spoken == 0 => report(&mut writer, &e),
        _ => (writer.out)(Reply::Done),
    }
}

fn report(writer: &mut Writer<'_>, error: &anyhow::Error) -> io::Result<()> {
    eprintln!("cannot speak: {error:#}");
    (writer.out)(Reply::Error(format!("{error:#}")))
}
