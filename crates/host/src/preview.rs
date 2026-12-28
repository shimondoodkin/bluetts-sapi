//! Hearing a voice from the settings window.

use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicU64, Ordering},
};

use anyhow::{Result, bail};
use bluetts_protocol::{Fragment, Reply, SpeakRequest};
use bluetts_voices::Voice;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FLAGS, SND_MEMORY, SND_NODEFAULT};
use windows::core::PCWSTR;

use crate::speak::{Synth, speak};

const HEBREW: &str = "שלום, כך נשמע הקול הזה.";

fn sample(latin_lang: &str) -> &'static str {
    match latin_lang {
        "de" => "Hallo, so klingt diese Stimme.",
        "es" => "Hola, así suena esta voz.",
        "it" => "Ciao, così suona questa voce.",
        "ru" => "Здравствуйте, вот так звучит этот голос.",
        _ => "Hello, this is how this voice sounds.",
    }
}

/// A sentence in Hebrew and one in the voice's Latin-text language, as a WAV
/// file. It takes its turns with the programs speaking.
pub fn wav(synth: &Mutex<dyn Synth>, voice: &Voice) -> Result<Vec<u8>> {
    let fragments = [HEBREW, sample(&voice.latin_lang)]
        .into_iter()
        .map(|text| Fragment::Text { text: text.into(), src_offset: 0, lang_id: 0, rate: 0, volume: 100 })
        .collect();
    let mut pcm = Vec::new();
    let mut failure = None;
    speak(synth, voice, &SpeakRequest { rate: 0, volume: 100, fragments }, &|| true, &mut |reply| {
        match reply {
            Reply::Audio(audio) => pcm.extend(audio),
            Reply::Error(message) => failure = Some(message),
            _ => {}
        }
        Ok(())
    })?;
    if let Some(message) = failure {
        bail!(message);
    }
    let data = u32::try_from(pcm.len())?;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + data).to_le_bytes());
    // PCM, mono, 44.1 kHz, 16 bit.
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(44_100u32.to_le_bytes());
    wav.extend(88_200u32.to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend(data.to_le_bytes());
    wav.extend(pcm);
    Ok(wav)
}

/// What is playing: Windows reads it while it plays.
static PLAYING: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Plays a WAV file in memory, stopping whatever was playing.
pub fn play(wav: Vec<u8>) {
    let mut playing = PLAYING.lock().unwrap_or_else(PoisonError::into_inner);
    silence();
    *playing = wav;
    if !playing.is_empty() {
        // With SND_MEMORY the "name" is the file itself.
        let sound = PCWSTR(playing.as_ptr().cast());
        unsafe {
            let _ = PlaySoundW(sound, None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
        }
    }
}

/// Counts the stops, so a preview made too late is not played.
static STOPS: AtomicU64 = AtomicU64::new(0);

/// Taken before making a preview, for [`play_if`].
pub fn ticket() -> u64 {
    STOPS.load(Ordering::SeqCst)
}

/// Plays unless [`stop`] was called since `ticket` was taken.
pub fn play_if(ticket: u64, wav: Vec<u8>) -> bool {
    let wanted = ticket == self::ticket();
    if wanted {
        play(wav);
    }
    wanted
}

pub fn stop() {
    STOPS.fetch_add(1, Ordering::SeqCst);
    play(Vec::new());
}

fn silence() {
    unsafe {
        let _ = PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0));
    }
}
