//! Turns one request into audio and events.

use std::{
    collections::HashMap,
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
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

fn synthesize(
    synth: &Mutex<dyn Synth>,
    voice: &Voice,
    sentence: &Sentence,
    speed: f64,
) -> anyhow::Result<Vec<f32>> {
    // The lock is held for one sentence: programs speaking at once take turns.
    let mut synth = synth.lock().unwrap_or_else(PoisonError::into_inner);
    let mut audio = Vec::new();
    catch_unwind(AssertUnwindSafe(|| {
        synth.synth(&sentence.text, sentence.lang, voice, speed, &mut |chunk| {
            audio.extend_from_slice(chunk);
            Ok(())
        })
    }))
    .map_err(|_| anyhow!("the speech engine crashed on this sentence"))??;
    Ok(audio)
}

/// Sends a request's audio and events to `out`, ending with `Done` or `Error`.
/// Fails only when `out` does: the program has stopped listening.
pub fn speak(
    synth: &Mutex<dyn Synth>,
    voice: &Voice,
    req: &SpeakRequest,
    out: &mut dyn FnMut(Reply) -> io::Result<()>,
) -> io::Result<()> {
    let mut writer = Writer { out, bytes: 0 };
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
                    let audio = match synthesize(synth, voice, &sentence, speed) {
                        Ok(audio) => audio,
                        Err(e) => return (writer.out)(Reply::Error(format!("{e:#}"))),
                    };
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
    (writer.out)(Reply::Done)
}
