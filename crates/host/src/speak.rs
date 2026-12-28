//! Turns one request into audio and events.

use std::{
    collections::{BTreeMap, HashMap},
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, PoisonError},
};

use anyhow::{Context, anyhow};
use blue_rs::{
    BlueTts, SynthesisOptions, VoiceStyle,
    phonemize::{Language, Phonemizer},
};
use bluetts_protocol::{Fragment, Reply, SpeakRequest};
use bluetts_voices::Voice;

use crate::text::{self, Sentence};

const RATE: u64 = 44_100;
/// Audio goes out in tenths of a second, so an abort is noticed quickly.
const AUDIO_PIECE: usize = 8_820;

pub trait Synth: Send {
    /// Loads whatever is needed. An error here fails every sentence.
    fn ready(&mut self) -> anyhow::Result<()> {
        Ok(())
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

/// The BlueV3 models on the CPU, int8 step model.
pub struct BlueSynth {
    tts: BlueTts,
    phonemizer: Phonemizer,
    models: PathBuf,
    styles: HashMap<PathBuf, VoiceStyle>,
}

impl BlueSynth {
    pub fn load(models: &Path) -> anyhow::Result<Self> {
        crate::init_ort()?;
        Ok(Self {
            tts: BlueTts::from_dir(models).context("load model")?,
            phonemizer: Phonemizer::open(
                Some(models.join("renikud-plus.onnx")),
                Some(models.join("polyg2p")),
                Language::Hebrew,
            )
            .context("load front end")?,
            models: models.to_path_buf(),
            styles: HashMap::new(),
        })
    }
}

impl Synth for BlueSynth {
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
        if !self.styles.contains_key(&path) {
            self.styles.insert(path.clone(), VoiceStyle::from_json(&path)?);
        }
        let options = SynthesisOptions {
            lang: Language::try_from(lang)?.code().to_owned(),
            speed,
            ..Default::default()
        };
        self.tts.synthesize_text_streaming(&mut self.phonemizer, text, &self.styles[&path], options, on_chunk)?;
        Ok(())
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

enum Spoken {
    Audio(Vec<f32>),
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
) -> Spoken {
    // One sentence per turn: programs speaking at once alternate.
    let _turn = Turn::take(std::ptr::from_ref(synth).cast::<u8>() as usize);
    let mut synth = synth.lock().unwrap_or_else(PoisonError::into_inner);
    let mut audio = Vec::new();
    let mut gone = false;
    let result = catch_unwind(AssertUnwindSafe(|| {
        if let Err(e) = synth.ready() {
            return Err(Spoken::Unready(e));
        }
        synth
            .synth(&sentence.text, sentence.lang, voice, speed, &mut |chunk| {
                audio.extend_from_slice(chunk);
                gone = !listening();
                anyhow::ensure!(!gone, "cancelled");
                Ok(())
            })
            .map_err(Spoken::Failed)
    }));
    match result {
        _ if gone => Spoken::Gone,
        Ok(Ok(())) => Spoken::Audio(audio),
        Ok(Err(spoken)) => spoken,
        Err(_) => Spoken::Failed(anyhow!("the speech engine crashed on this sentence")),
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
                    let audio = match synthesize(synth, voice, &sentence, speed, listening) {
                        Spoken::Audio(audio) => audio,
                        Spoken::Gone => return Err(io::ErrorKind::BrokenPipe.into()),
                        Spoken::Unready(e) => return report(&mut writer, &e),
                        // A line the engine cannot read must not end the reading.
                        Spoken::Failed(e) => {
                            eprintln!("skipped a sentence: {e:#}");
                            failure = Some(e);
                            continue;
                        }
                    };
                    spoken += 1;
                    let starts = text::word_starts(&sentence.words, audio.len());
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
